use axum::{
    Router,
    http::{HeaderMap, StatusCode, Uri},
    routing::get,
};
use serde_json::{Value, json};
use std::{net::SocketAddr, time::Duration};
use tempfile::tempdir;
use tokio::{net::TcpListener, sync::oneshot};
use zornu_types::{CredentialDefinition, CredentialHandshake, CredentialPromptEvent};

use crate::AppState;

struct SystemEntry(keyring::Entry);
impl Drop for SystemEntry {
    fn drop(&mut self) {
        if let Err(err) = self.0.delete_credential()
            && !matches!(err, keyring::Error::NoEntry)
        {
            eprintln!("无法删除隔离测试的临时凭据：{err}");
            assert!(std::thread::panicking(), "临时测试凭据未清理");
        }
    }
}

fn definition(state: &AppState) -> (SystemEntry, CredentialDefinition) {
    let unique = format!("zornu-http-test-{:016x}", getrandom::u64().unwrap());
    let path = dunce::canonicalize(state.home()).unwrap();
    let namespace = blake3::hash(path.as_os_str().as_encoded_bytes());
    let entry = keyring::Entry::new(&format!("ZORNU-{namespace}"), &unique).unwrap();
    let def = CredentialDefinition {
        provider: unique,
        display_name: "Isolated HTTP test".into(),
        fields: vec!["test".into()],
        handshake: None,
    };
    (SystemEntry(entry), def)
}

use crate::http_tests::host;

async fn open_form(client: &reqwest::Client, url: &str) -> CredentialDefinition {
    let page = client
        .get(url)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(
        page.text().await.unwrap(),
        include_str!("credential-form.html")
    );
    client
        .get(format!("{url}/definition"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn submit(client: &reqwest::Client, url: &str, secret: &str) -> Value {
    let body = json!({"test":secret});
    assert_eq!(
        client.post(url).json(&body).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let response = client
        .post(url)
        .header("x-zornu-ui", "1")
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let value = response.json::<Value>().await.unwrap();
    assert!(status.is_success(), "{value}");
    value
}

#[tokio::test]
async fn offline_form_accepts_only_its_ticket_and_shuts_down_after_submission() {
    let temp = tempdir().unwrap();
    let state = AppState::local(temp.path().to_owned()).unwrap();
    let (_cleanup, mut def) = definition(&state);
    let handshake = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = handshake.local_addr().unwrap();
    let request_target = "/verify?scope=read%2Fjobs&tenant=blue";
    def.handshake = Some(CredentialHandshake {
        url: format!("HTTP://{address}/unused/..{request_target}#local-only"),
        field: "test".into(),
        header: "X-Test-Key".into(),
    });
    let check = tokio::spawn(async move {
        let server = Router::new().route(
            "/verify",
            get(move |uri: Uri, headers: HeaderMap| async move {
                if uri
                    .path_and_query()
                    .is_some_and(|v| v.as_str() == request_target)
                    && headers
                        .get("X-Test-Key")
                        .is_some_and(|v| v == "zornu-test-ephemeral-value")
                {
                    StatusCode::NO_CONTENT
                } else {
                    StatusCode::UNAUTHORIZED
                }
            }),
        );
        axum::serve(handshake, server).await.unwrap();
    });
    state.inner.vault.define(&def).unwrap();
    let other = state.inner.vault.begin(&def.provider).unwrap();
    let (send, receive) = oneshot::channel();
    let task = tokio::spawn(async move {
        state
            .credential_prompt(&def.provider, |url| {
                send.send(url.to_string()).unwrap();
                Ok(())
            })
            .await
    });
    let url = receive.await.unwrap();
    let base = url.split("/api/").next().unwrap();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let shown = open_form(&client, &url).await.handshake.unwrap();
    assert_eq!(shown.url, format!("http://{address}{request_target}"));
    assert_eq!(shown.field, "test");
    assert_eq!(shown.header, "X-Test-Key");
    for forbidden in [
        "/mcp",
        "/api/projects",
        &format!("/api/credentials/prompts/{}", other.nonce),
    ] {
        assert_eq!(
            client
                .get(format!("{base}{forbidden}"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
    }
    let result = submit(&client, &url, "zornu-test-ephemeral-value").await;
    assert_eq!(result, json!({"status":"verified"}));
    assert_eq!(task.await.unwrap().unwrap(), result);
    assert!(client.get(url).send().await.is_err());
    check.abort();
}

fn fixture_connector(dir: &std::path::Path, provider: &str) {
    use std::fs;
    fs::create_dir_all(dir.join("files")).unwrap();
    fs::create_dir(dir.join("previews")).unwrap();
    fs::write(dir.join("AGENT_GUIDE.md"), "Store a test result.").unwrap();
    let script = r#"const fs = require('node:fs');
const value = process.env.ZORNU_CRED_TEST;
const halfway = Math.ceil(value.length / 2);
process.stdout.write(value.slice(0, halfway));
process.stderr.write(value.slice(0, halfway));
setTimeout(() => {
    process.stdout.write(value.slice(halfway));
    process.stderr.write(value.slice(halfway));
    fs.writeFileSync(process.env.ZORNU_OUTPUT_PATH, 'ready');
}, 40);
"#;
    fs::write(dir.join("files/probe.cjs"), script).unwrap();
    let asset = json!({"id":"test-connector","version":"1.0.0","name":"test","role":"tool","form":"connector","modality":"code","category":"制作与工具","tags":[],"summary":"isolated test",
        "auth":{"provider":provider,"env_map":{"test":"ZORNU_CRED_TEST"}},
        "execution":{"driver":"node_script","entry":"files/probe.cjs","timeout_sec":10},
        "files":[{"path":"files/probe.cjs","blake3":blake3::hash(script.as_bytes()).to_hex().as_str()}]
    });
    fs::write(dir.join("asset.json"), serde_json::to_vec(&asset).unwrap()).unwrap();
}

async fn call_over_http(
    client: &reqwest::Client,
    address: SocketAddr,
    project: &std::path::Path,
) -> String {
    let url = format!("http://{address}/mcp");
    let request = || {
        client
            .post(&url)
            .header("accept", "application/json, text/event-stream")
    };
    let init=request().json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"credential-test","version":"1"}}}))
        .send().await.unwrap().error_for_status().unwrap();
    let session = init.headers()["mcp-session-id"].clone();
    let version = init.json::<Value>().await.unwrap()["result"]["protocolVersion"]
        .as_str()
        .unwrap()
        .to_owned();
    let active = || {
        request()
            .header("mcp-session-id", &session)
            .header("mcp-protocol-version", &version)
    };
    active()
        .json(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let reply=active().json(&json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
        "name":"zornu_connector_call","arguments":{"action":"call","project_dir":project,"asset_uid":"test-connector@1.0.0","output":"output.txt"}
    }})).send().await.unwrap().error_for_status().unwrap().text().await.unwrap();
    client
        .delete(url)
        .header("mcp-session-id", session)
        .header("mcp-protocol-version", version)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    reply
}

fn assert_files_scrubbed(root: &std::path::Path, secret: &str) {
    for child in std::fs::read_dir(root).unwrap() {
        let child = child.unwrap();
        if child.file_type().unwrap().is_dir() {
            assert_files_scrubbed(&child.path(), secret);
            continue;
        }
        let bytes = std::fs::read(child.path()).unwrap();
        assert!(
            !bytes
                .windows(secret.len())
                .any(|part| part == secret.as_bytes()),
            "temporary file contained an unfiltered credential: {}",
            child.file_name().to_string_lossy()
        );
    }
}

#[tokio::test]
async fn online_keyring_input_and_connector_redact_mcp_sse_output_and_database() {
    let temp = tempdir().unwrap();
    let state = AppState::local(temp.path().join("home")).unwrap();
    let (_cleanup, def) = definition(&state);
    state.inner.vault.define(&def).unwrap();
    let _db = zornu_core::db::open_in(state.home()).unwrap();
    let publisher = state.inner.events.clone();
    let _watcher = zornu_core::indexer::ProjectWatcher::start(state.home(), move |event| {
        let _ = publisher.send(crate::events::Notification::project(&event).unwrap());
    })
    .unwrap();
    let package = temp.path().join("package");
    let project = temp.path().join("project");
    std::fs::create_dir(&project).unwrap();
    fixture_connector(&package, &def.provider);
    let (address, serving) = host(state.clone()).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut events = client
        .get(format!("http://{address}/api/events?client=workbench"))
        .send()
        .await
        .unwrap();
    let task = tokio::spawn(async move {
        state
            .credential_prompt(&def.provider, |_| panic!("工作台已订阅"))
            .await
    });
    let mut incoming = Vec::new();
    let entry = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            incoming.extend(events.chunk().await.unwrap().unwrap());
            let text = std::str::from_utf8(&incoming).unwrap();
            if text.contains("\n\n") {
                assert!(text.contains("event: credential_prompt"));
                let data = text.lines().find_map(|s| s.strip_prefix("data: ")).unwrap();
                break serde_json::from_str::<CredentialPromptEvent>(data).unwrap();
            }
        }
    })
    .await
    .unwrap();
    let url = format!("http://{address}{}", entry.url);
    let shown = open_form(&client, &url).await;
    assert_eq!(shown.fields, ["test"]);
    assert!(shown.handshake.is_none());
    let secret = format!("zornu-test-runtime-{:016x}", getrandom::u64().unwrap());
    let result = submit(&client, &url, &secret).await;
    assert_eq!(result, json!({"status":"configured"}));
    assert_eq!(task.await.unwrap().unwrap(), result);
    let api = format!("http://{address}/api");
    client
        .post(format!("{api}/assets"))
        .json(&json!({"folder_path":package}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let snapshot = client
        .post(format!("{api}/projects"))
        .json(&json!({"project_dir":project,"project_type":"video"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let reply = call_over_http(&client, address, &project).await;
    assert!(
        !reply.contains(&secret),
        "MCP contained an unfiltered credential"
    );
    let frame: Value = serde_json::from_str(&reply).unwrap();
    assert_ne!(frame["result"]["isError"], true, "{frame}");
    let receipt = &frame["result"]["structuredContent"]["result"];
    assert_eq!(receipt["stdout"], "[REDACTED]");
    assert_eq!(receipt["stderr"], "[REDACTED]");
    assert_eq!(std::fs::read(project.join("output.txt")).unwrap(), b"ready");
    let id = snapshot["manifest"]["project_id"].as_str().unwrap();
    client
        .post(format!("{api}/projects/{id}/checkpoints"))
        .json(&json!({"title":"scan complete","summary":"fixture","items":[]}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !String::from_utf8_lossy(&incoming).contains("scan complete") {
            incoming.extend(events.chunk().await.unwrap().unwrap());
        }
    })
    .await
    .unwrap();
    assert!(
        !String::from_utf8_lossy(&incoming).contains(&secret),
        "SSE contained an unfiltered credential"
    );
    assert!(temp.path().join("home/zornu.db-wal").exists());
    assert_files_scrubbed(temp.path(), &secret);
    assert!(
        client
            .get(&url)
            .send()
            .await
            .unwrap()
            .status()
            .is_client_error()
    );
    serving.abort();
}

#[tokio::test]
async fn offline_form_expires_after_five_minutes() {
    let temp = tempdir().unwrap();
    let state = AppState::local(temp.path().to_owned()).unwrap();
    let def = CredentialDefinition {
        provider: "expiry".into(),
        display_name: "Expiry".into(),
        fields: vec!["test".into()],
        handshake: None,
    };
    state.inner.vault.define(&def).unwrap();
    let (send, receive) = oneshot::channel();
    let task = tokio::spawn(async move {
        state
            .credential_prompt(&def.provider, |url| {
                send.send(url.to_owned()).unwrap();
                Ok(())
            })
            .await
    });
    let url = receive.await.unwrap();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    assert_eq!(
        client.get(&url).send().await.unwrap().status(),
        StatusCode::OK
    );
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(301)).await;
    assert!(task.await.unwrap().is_err());
    assert!(client.get(url).send().await.is_err());
}

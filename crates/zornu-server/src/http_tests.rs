use crate::AppState;

pub(super) async fn host(state: AppState) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    state.inner.address.set(address).unwrap();
    let serving = tokio::spawn(async move {
        axum::serve(
            listener,
            crate::router(state).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    (address, serving)
}

#[tokio::test]
async fn downloads_and_transfers_an_archive_between_two_local_libraries() {
    let temp = tempdir().unwrap();
    let source = AppState::local(temp.path().join("source")).unwrap();
    let target = AppState::local(temp.path().join("target")).unwrap();
    let package = temp.path().join("fixture");
    fs::create_dir_all(package.join("files")).unwrap();
    fs::create_dir(package.join("previews")).unwrap();
    fs::write(package.join("files/story"), b"fixture").unwrap();
    fs::write(package.join("AGENT_GUIDE.md"), "Share this story.").unwrap();
    let manifest = serde_json::json!({"id":"shared","version":"1.2.3","name":"Story","role":"template","form":"blueprint","modality":"doc","category":"制作与工具","tags":[],"summary":"Sample",
        "files":[{"path":"files/story","blake3":blake3::hash(b"fixture").to_hex().as_str()}]});
    fs::write(
        package.join("asset.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    let original = source
        .with_store(move |store| store.register(&package))
        .await
        .unwrap();
    let (a, service_a) = host(source).await;
    let (b, service_b) = host(target).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let archive = client
        .get(format!("http://{a}/api/assets/shared@1.2.3/archive"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(archive.headers()["content-type"], "application/zip");
    assert!(
        archive.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .contains("shared@1.2.3.zornu.zip")
    );
    let saved = temp.path().join("download.zornu.zip");
    fs::write(&saved, archive.bytes().await.unwrap()).unwrap();
    let result = client
        .post(format!("http://{b}/api/assets/import"))
        .json(&serde_json::json!({"archive_path":saved}))
        .send()
        .await
        .unwrap();
    let status = result.status();
    let report: serde_json::Value = result.json().await.unwrap();
    assert!(status.is_success(), "{report}");
    assert_eq!(
        report["bundle"]["packages"][0]["content_hash"],
        original.content_hash
    );
    let asset = client
        .get(format!("http://{b}/api/assets/shared@1.2.3"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert_eq!(asset["version"], "1.2.3");
    service_a.abort();
    service_b.abort();
}

#[tokio::test]
async fn serves_asset_previews_and_lists_credential_providers_for_the_workbench() {
    let temp = tempdir().unwrap();
    let outside = temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), b"host secret").unwrap();
    let state = AppState::local(temp.path().join("home")).unwrap();
    let package = temp.path().join("fixture");
    fs::create_dir_all(package.join("files")).unwrap();
    fs::create_dir(package.join("previews")).unwrap();
    fs::write(package.join("files/story"), b"fixture").unwrap();
    fs::write(package.join("previews/cover.png"), b"\x89PNG preview").unwrap();
    fs::write(package.join("AGENT_GUIDE.md"), "Preview this story.").unwrap();
    let manifest = serde_json::json!({"id":"preview","version":"1.0.0","name":"Story","role":"template","form":"blueprint","modality":"doc","category":"制作与工具","tags":[],"summary":"Sample",
        "files":[{"path":"files/story","blake3":blake3::hash(b"fixture").to_hex().as_str()}]});
    fs::write(
        package.join("asset.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    state
        .with_store(move |store| store.register(&package))
        .await
        .unwrap();
    let installed = state
        .with_store(|store| {
            store.asset_directory(&"preview@1.0.0".parse::<zornu_types::AssetUid>().unwrap())
        })
        .await
        .unwrap();
    directory_link(&installed.join("previews/escape"), &outside);
    let definition: zornu_types::CredentialDefinition = serde_json::from_value(
        serde_json::json!({"provider":"suno","display_name":"Suno","fields":["api_key"]}),
    )
    .unwrap();
    state.inner.vault.define(&definition).unwrap();
    let (addr, service) = host(state).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{addr}/api");
    let preview = client
        .get(format!(
            "{base}/assets/preview@1.0.0/files/previews/cover.png"
        ))
        .header("range", "bytes=0-3")
        .send()
        .await
        .unwrap();
    assert_eq!(preview.status().as_u16(), 206);
    assert_eq!(&preview.bytes().await.unwrap()[..], b"\x89PNG");
    let missing = client
        .get(format!(
            "{base}/assets/preview@1.0.0/files/previews/none.png"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status().as_u16(), 404);
    let escaped = client
        .get(format!(
            "{base}/assets/preview@1.0.0/files/previews/escape/secret.txt"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(escaped.status().as_u16(), 403);
    let providers: serde_json::Value = client
        .get(format!("{base}/credentials/providers"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(providers[0][0]["provider"], "suno");
    assert_eq!(providers[0][1], "unconfigured");
    let denied = client
        .post(format!("{base}/credentials/providers/suno/prompt"))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status().as_u16(), 403);
    let unknown = client
        .post(format!("{base}/credentials/providers/none/prompt"))
        .header("x-zornu-ui", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(unknown.status().as_u16(), 404);
    let started = client
        .post(format!("{base}/credentials/providers/suno/prompt"))
        .header("x-zornu-ui", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(started.status().as_u16(), 202);
    let body: zornu_types::CredentialPromptEvent = started.json().await.unwrap();
    let form = client
        .get(format!("http://{addr}{}", body.url))
        .send()
        .await
        .unwrap();
    assert_eq!(form.status().as_u16(), 200);
    service.abort();
}
use axum::http::StatusCode;
use std::{fs, net::SocketAddr, path::Path, time::Duration};
use tempfile::tempdir;
use tokio::net::TcpListener;
use zornu_types::ProjectType;

fn directory_link(link: &Path, source: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(source, link).unwrap();
    #[cfg(windows)]
    {
        let status=std::process::Command::new("powershell")
            .args(["-NoProfile","-Command","$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:ZORNU_TEST_LINK -Target $env:ZORNU_TEST_TARGET | Out-Null"])
            .env("ZORNU_TEST_LINK",link).env("ZORNU_TEST_TARGET",source).status().unwrap();
        assert!(status.success());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_http_ranges_are_bounded_and_controls_require_a_local_ui() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let outside = temp.path().join("outside");
    fs::create_dir(&project).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(project.join("clip.mp4"), b"0123456789").unwrap();
    fs::write(outside.join("fixture"), b"outside").unwrap();
    directory_link(&project.join("linked"), &outside);
    let state = AppState::local(temp.path().join("home")).unwrap();
    let id = state
        .with_store(move |s| {
            Ok(
                s.index_project(&project, Some("test project"), Some(ProjectType::Video))?
                    .manifest
                    .project_id,
            )
        })
        .await
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            crate::router(state).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{addr}/api/projects/{id}");
    let media = format!("{base}/files/clip.mp4");
    assert_eq!(
        client
            .get(&media)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap()
            .as_ref(),
        b"0123456789"
    );
    for (range, expected, area) in [
        ("bytes=2-4", "234", "bytes 2-4/10"),
        ("bytes=-2", "89", "bytes 8-9/10"),
        ("bytes=8-", "89", "bytes 8-9/10"),
        ("bytes=8-99", "89", "bytes 8-9/10"),
    ] {
        let response = client
            .get(&media)
            .header("range", range)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()["content-range"], area);
        assert_eq!(response.headers()["accept-ranges"], "bytes");
        assert_eq!(response.text().await.unwrap(), expected);
    }
    let unsatisfied = client
        .get(&media)
        .header("range", "bytes=99-")
        .send()
        .await
        .unwrap();
    assert_eq!(unsatisfied.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(unsatisfied.headers()["content-range"], "bytes */10");
    assert_eq!(
        client
            .get(format!("{base}/files/linked/fixture"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    // The encoded separator is interpreted once at the real URL boundary.
    assert_eq!(
        client
            .get(format!("{base}/files/%2E%2E%2Foutside%2Ffixture"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let control = format!("{base}/entries/example/launch");
    assert_eq!(
        client.post(&control).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        client
            .post(control)
            .header("x-zornu-ui", "1")
            .header("Origin", "http://outside.invalid")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        client
            .post(format!("http://{addr}/mcp"))
            .header("Host", "outside.invalid")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    server.abort();
}

#[tokio::test]
async fn discovery_identifies_the_matching_home_and_real_ephemeral_port() {
    let temp = tempdir().unwrap();
    let home = temp.path().join("home");
    fs::create_dir(&home).unwrap();
    fs::write(home.join("config.toml"), "check_updates=false").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    assert!(crate::local_endpoint(&home).await.unwrap().is_none());
    let server = tokio::spawn(crate::serve(listener, home.clone()));
    tokio::time::timeout(Duration::from_secs(5), async {
        while crate::local_endpoint(&home)
            .await
            .unwrap()
            .map(|e| e.address)
            != Some(addr)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let other = temp.path().join("other-home");
    let _other_owner = crate::discovery::Instance::register(&other, addr).unwrap();
    assert!(crate::local_endpoint(&other).await.unwrap().is_none());
    let stale_record = fs::read(home.join("server.json")).unwrap();
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
    // A hard-killed process releases its OS lock but leaves its former record.
    fs::write(home.join("server.json"), stale_record).unwrap();
    assert!(crate::local_endpoint(&home).await.unwrap().is_none());
}

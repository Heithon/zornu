use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Method, RequestBuilder, redirect::Policy};
use serde_json::{Value, json};
use std::time::Duration;
use zornu_types::ToolCall;

use super::protocol::VERSION;

pub(super) struct Remote {
    client: Client,
    url: String,
    session: Option<String>,
}

impl Remote {
    pub async fn connect(endpoint: crate::LocalEndpoint) -> Result<Self> {
        ensure!(
            endpoint.address.ip().is_loopback(),
            "本机服务必须使用回环地址"
        );
        let mut remote = Self {
            client: Client::builder()
                .no_proxy()
                .redirect(Policy::none())
                .build()?,
            url: format!("http://{}/mcp", endpoint.address),
            session: None,
        };
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":VERSION,"capabilities":{},"clientInfo":{"name":"zornu-cli","version":env!("CARGO_PKG_VERSION")}
        }});
        let response = remote
            .request(Method::POST)
            .json(&init)
            .timeout(Duration::from_secs(5))
            .send()
            .await?
            .error_for_status()?;
        ensure!(
            response
                .headers()
                .get(crate::discovery::INSTANCE_HEADER)
                .and_then(|h| h.to_str().ok())
                == Some(endpoint.instance.as_str()),
            "本机工作台实例在连接期间已变化"
        );
        remote.session = Some(
            response
                .headers()
                .get("mcp-session-id")
                .context("本机 MCP 服务缺少会话标识")?
                .to_str()?
                .to_owned(),
        );
        let initialized: Value = response.json().await?;
        ensure!(
            initialized["result"]["protocolVersion"] == VERSION,
            "本机 MCP 版本协商失败"
        );
        remote
            .request(Method::POST)
            .json(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .timeout(Duration::from_secs(5))
            .send()
            .await?
            .error_for_status()?;
        Ok(remote)
    }

    fn request(&self, method: Method) -> RequestBuilder {
        let mut request = self
            .client
            .request(method, &self.url)
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", VERSION);
        if let Some(session) = &self.session {
            request = request.header("mcp-session-id", session);
        }
        request
    }

    pub async fn call(&self, tool: ToolCall) -> Result<Value> {
        let request = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":tool});
        let mut reply: Value = self
            .request(Method::POST)
            .json(&request)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        if let Some(message) = reply["error"]["message"].as_str() {
            bail!("{message}");
        }
        if reply["result"]["isError"] == true {
            bail!(
                "{}",
                reply["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap_or("本机工具调用失败")
            );
        }
        reply["result"]["structuredContent"]
            .get_mut("result")
            .map(Value::take)
            .context("本机服务缺少操作结果")
    }

    pub async fn close(mut self) {
        let request = self.request(Method::DELETE).timeout(Duration::from_secs(5));
        self.session = None;
        // A cleanup error must preserve the result of a completed write.
        if let Err(err) = request.send().await.and_then(|r| r.error_for_status()) {
            eprintln!("MCP 会话清理失败：{err}");
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        if self.session.is_some() {
            let request = self.request(Method::DELETE).timeout(Duration::from_secs(5));
            tokio::spawn(async move {
                if let Err(err) = request.send().await {
                    eprintln!("取消本机 MCP 会话失败：{err}");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Remote;
    use std::{fs, path::Path, time::Duration};
    use tokio::net::TcpListener;
    use zornu_types::ProjectIndexRequest;

    async fn ready(home: &Path) -> crate::LocalEndpoint {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(endpoint) = crate::local_endpoint(home).await.unwrap() {
                    return endpoint;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reused_port_cannot_deliver_a_write_to_a_different_home() {
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("first");
        let replacement = temp.path().join("second");
        for home in [&original, &replacement] {
            fs::create_dir(home).unwrap();
            fs::write(home.join("config.toml"), "check_updates=false").unwrap();
        }
        let first = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let old_server = tokio::spawn(crate::serve(first, original.clone()));
        let discovered = ready(&original).await;
        old_server.abort();
        assert!(old_server.await.unwrap_err().is_cancelled());

        let second = TcpListener::bind(discovered.address).await.unwrap();
        let new_server = tokio::spawn(crate::serve(second, replacement.clone()));
        let fresh = ready(&replacement).await;
        assert_eq!(discovered.address, fresh.address);
        assert_ne!(discovered.instance, fresh.instance);
        let project = temp.path().join("project");
        fs::create_dir(&project).unwrap();
        let write = zornu_types::ToolCall::ProjectIndex(ProjectIndexRequest {
            project_dir: project.to_str().unwrap().to_owned(),
            name: Some("should not be written".into()),
            project_type: Some(zornu_types::ProjectType::Video),
        });
        let result = match Remote::connect(discovered).await {
            Ok(session) => session.call(write).await,
            Err(err) => Err(err),
        };
        assert!(result.unwrap_err().to_string().contains("实例"));
        assert!(!project.join("zornu.json").exists());
        assert!(
            zornu_core::store::AssetStore::open_in(&replacement)
                .unwrap()
                .list_projects()
                .unwrap()
                .is_empty()
        );
        Remote::connect(fresh)
            .await
            .unwrap()
            .call(zornu_types::ToolCall::Search(Default::default()))
            .await
            .unwrap();
        new_server.abort();
        assert!(new_server.await.unwrap_err().is_cancelled());
    }
}

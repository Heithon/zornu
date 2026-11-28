use std::{
    collections::BTreeMap,
    io,
    net::{Ipv4Addr, SocketAddr},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::Ordering,
};

use crate::{
    AppState,
    error::{HttpError, HttpResult},
    events::{Notification, loopback, require_ui},
};
use anyhow::{Result, ensure};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path as AxumPath, State},
    http::{HeaderMap, StatusCode, header},
    middleware,
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde_json::Value;
use tokio::{net::TcpListener, sync::oneshot};
use zeroize::{Zeroize, Zeroizing};
use zornu_types::{
    AssetForm, ConnectorCall, ConnectorRequest, CredentialPromptEvent, DefineCredential,
    PromptCredential,
};

pub(crate) fn router() -> Router<AppState> {
    let submit_form = Router::new()
        .route("/api/credentials/providers", post(define_provider))
        .route("/api/credentials/prompts/{nonce}", post(submit))
        .route("/api/credentials/providers/{provider}/prompt", post(prompt))
        .route_layer(DefaultBodyLimit::max(64 * 1024))
        .route_layer(middleware::from_fn(require_ui));
    Router::new()
        .route("/api/credentials/providers", get(providers))
        .route("/api/credentials/prompts/{nonce}",get(page))
        .route("/api/credentials/prompts/{nonce}/definition",get(definition))
        .route("/api/credentials/form.js",get(|| async {
            ([(header::CONTENT_TYPE,"text/javascript; charset=utf-8")],include_str!("credential-form.js"))
        }))
        .merge(submit_form)
        .layer(middleware::map_response(|mut response:Response| async move {
            response.headers_mut().insert(header::CACHE_CONTROL, "no-store".parse().expect("static header"));
            response.headers_mut().insert(header::REFERRER_POLICY, "no-referrer".parse().expect("static header"));
            response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, "default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'self'; base-uri 'none'; form-action 'self'".parse().expect("static header"));
            response
        }))
}

async fn page(
    State(state): State<AppState>,
    AxumPath(nonce): AxumPath<String>,
) -> HttpResult<Html<&'static str>> {
    state
        .inner
        .vault
        .form(&nonce)
        .map_err(anyhow::Error::from)?;
    Ok(Html(include_str!("credential-form.html")))
}

async fn definition(
    State(state): State<AppState>,
    AxumPath(nonce): AxumPath<String>,
) -> HttpResult<impl IntoResponse> {
    Ok(Json(
        state
            .inner
            .vault
            .form(&nonce)
            .map_err(anyhow::Error::from)?,
    ))
}

async fn providers(State(state): State<AppState>) -> HttpResult<impl IntoResponse> {
    let list = tokio::task::spawn_blocking(move || state.inner.vault.providers())
        .await
        .map_err(anyhow::Error::from)?
        .map_err(anyhow::Error::from)?;
    Ok(Json(list))
}

async fn define_provider(
    State(state): State<AppState>,
    Json(DefineCredential { definition }): Json<DefineCredential>,
) -> HttpResult<impl IntoResponse> {
    let receipt = tokio::task::spawn_blocking(move || state.inner.vault.define(&definition))
        .await
        .map_err(anyhow::Error::from)?
        .map_err(anyhow::Error::from)?;
    Ok(Json(receipt))
}

/// 由工作台用户主动发起录入。返回本机填写页路径并经 SSE 广播，密钥直接提交给该页。
async fn prompt(
    State(state): State<AppState>,
    AxumPath(provider): AxumPath<String>,
) -> HttpResult<impl IntoResponse> {
    let vault = state.clone();
    let pending = tokio::task::spawn_blocking(move || vault.inner.vault.begin(&provider))
        .await
        .map_err(anyhow::Error::from)?
        .map_err(anyhow::Error::from)?;
    let event = CredentialPromptEvent {
        url: format!("/api/credentials/prompts/{}", pending.nonce),
    };
    let _ = state
        .inner
        .events
        .send(Notification::new("credential_prompt", &event).map_err(anyhow::Error::from)?);
    tokio::spawn(async move {
        let _ = pending.wait().await;
    });
    Ok((StatusCode::ACCEPTED, Json(event)))
}

async fn submit(
    State(state): State<AppState>,
    AxumPath(nonce): AxumPath<String>,
    headers: HeaderMap,
    bytes: Bytes,
) -> HttpResult<impl IntoResponse> {
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.split(';').next())
        != Some("application/json")
    {
        return Err(HttpError(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "密钥表单应使用 JSON".into(),
        ));
    }
    let mut bytes: Vec<u8> = bytes.into();
    let fields = serde_json::from_slice::<BTreeMap<String, Zeroizing<String>>>(&bytes);
    bytes.as_mut_slice().zeroize();
    let submitted = fields.map_err(|_| HttpError::bad("密钥表单格式无效"))?;
    let result = state
        .inner
        .vault
        .submit(&nonce, submitted)
        .await
        .map_err(anyhow::Error::from)?;
    Ok(Json(result))
}

impl AppState {
    pub async fn connector(&self, request: ConnectorRequest) -> Result<Value> {
        match request {
            ConnectorRequest::CredDefine(DefineCredential { definition }) => {
                let state = self.clone();
                let result =
                    tokio::task::spawn_blocking(move || state.inner.vault.define(&definition))
                        .await??;
                Ok(serde_json::to_value(result)?)
            }
            ConnectorRequest::CredPrompt(PromptCredential { provider }) => {
                self.credential_prompt(&provider, open_page).await
            }
            ConnectorRequest::Call(ConnectorCall {
                project_dir,
                asset_uid,
                params,
                output,
            }) => {
                let (package, asset, workspace) = self
                    .with_store(move |s| {
                        let project = s.project_by_dir(Path::new(&project_dir))?;
                        Ok((
                            s.asset_directory(&asset_uid)?,
                            s.inspect_asset(&asset_uid)?,
                            project.workspace_dir,
                        ))
                    })
                    .await?;
                ensure!(asset.form == AssetForm::Connector, "该资产不是 connector");
                let state = self.clone();
                let (asset, secrets) = tokio::task::spawn_blocking(move || -> Result<_> {
                    let secrets = match &asset.auth {
                        Some(auth) => state.inner.vault.credentials(auth)?,
                        None => BTreeMap::new(),
                    };
                    Ok((asset, secrets))
                })
                .await??;
                let receipt = zornu_worker::sandbox::call_in(
                    self.home(),
                    &package,
                    &asset,
                    Path::new(&workspace),
                    params,
                    &output,
                    secrets,
                )
                .await?;
                Ok(serde_json::to_value(receipt)?)
            }
        }
    }

    pub(crate) async fn credential_prompt(
        &self,
        provider: &str,
        open: impl FnOnce(&str) -> io::Result<()>,
    ) -> Result<Value> {
        let prompt = self.inner.vault.begin(provider)?;
        let page = format!("/api/credentials/prompts/{}", prompt.nonce);
        let temporary;
        let address = if let Some(address) = self.inner.address.get() {
            temporary = None;
            *address
        } else {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
            let address = listener.local_addr()?;
            let allowed = page.clone();
            let app = router()
                .layer(middleware::from_fn(
                    move |request: axum::extract::Request, next: middleware::Next| {
                        let path = request.uri().path();
                        let matches = path == allowed
                            || path.strip_suffix("/definition") == Some(&allowed)
                            || path == "/api/credentials/form.js";
                        async move {
                            if matches {
                                next.run(request).await
                            } else {
                                StatusCode::NOT_FOUND.into_response()
                            }
                        }
                    },
                ))
                .layer(middleware::from_fn(loopback))
                .with_state(self.clone())
                .into_make_service_with_connect_info::<SocketAddr>();
            let (stop, finished) = oneshot::channel::<()>();
            let task = tokio::spawn(async move {
                axum::serve(listener, app)
                    .with_graceful_shutdown(async {
                        let _ = finished.await;
                    })
                    .await
            });
            temporary = Some((stop, task));
            address
        };
        let event = CredentialPromptEvent { url: page.clone() };
        let _ = self
            .inner
            .events
            .send(Notification::new("credential_prompt", &event)?);
        if self.inner.workbenches.load(Ordering::SeqCst) == 0 {
            open(&format!("http://{address}{page}"))?;
        }
        let receipt = prompt.wait().await;
        if let Some((stop, task)) = temporary {
            drop(stop);
            task.await??;
        }
        Ok(serde_json::to_value(receipt?)?)
    }
}

fn open_page(url: &str) -> io::Result<()> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("rundll32");
        cmd.arg("url.dll,FileProtocolHandler")
            .creation_flags(0x08000000);
        cmd
    };
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = Command::new("xdg-open");
    let mut child = cmd
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

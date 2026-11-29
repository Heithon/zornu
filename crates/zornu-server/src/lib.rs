//! Local HTTP host for the workbench and both agent transports.
mod asset_ops;
#[cfg(test)]
mod credential_tests;
mod credentials;
mod desktop;
mod discovery;
mod error;
mod events;
#[cfg(test)]
mod http_tests;
pub mod mcp;
mod media;
mod onboard;
mod routes;

#[cfg(feature = "embed-ui")]
mod assets_embed;

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, atomic::AtomicUsize},
};

use anyhow::Result;
use axum::{
    Json, Router, extract::State, http::header::CONTENT_TYPE, middleware, response::IntoResponse,
    routing::get,
};
use serde_json::json;
use tokio::{net::TcpListener, sync::broadcast};
use zornu_core::{
    indexer::ProjectWatcher,
    store::{self, AssetStore},
    updater::Updater,
    vault::Vault,
};
use zornu_worker::launcher::Launcher;

pub use discovery::{LocalEndpoint, local_endpoint};

#[derive(Clone)]
pub struct AppState {
    inner: Arc<Runtime>,
}

struct Runtime {
    home: PathBuf,
    address: OnceLock<SocketAddr>,
    instance: OnceLock<String>,
    vault: Vault,
    launcher: Launcher,
    updater: Updater,
    events: broadcast::Sender<events::Notification>,
    workbenches: Arc<AtomicUsize>,
}

impl AppState {
    /// Construct a local tool session. Explicit serve owns watching and periodic work.
    pub fn local(home: PathBuf) -> Result<Self> {
        let _store = AssetStore::open_in(&home)?;
        let home = dunce::canonicalize(home)?;
        Ok(Self {
            inner: Arc::new(Runtime {
                vault: Vault::new(&home),
                launcher: Launcher::default(),
                updater: Updater::new(&home)?,
                events: broadcast::channel(256).0,
                workbenches: Arc::new(AtomicUsize::new(0)),
                address: OnceLock::new(),
                instance: OnceLock::new(),
                home,
            }),
        })
    }

    pub fn home(&self) -> &Path {
        &self.inner.home
    }

    pub async fn with_store<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut AssetStore) -> store::Result<T> + Send + 'static,
    ) -> Result<T> {
        let home = self.home().to_owned();
        let value =
            tokio::task::spawn_blocking(move || operation(&mut AssetStore::open_in(&home)?))
                .await??;
        Ok(value)
    }
}

pub fn router(state: AppState) -> Router {
    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/events", get(events::subscribe))
        .route(
            "/schemas/asset.schema.json",
            get(|| async {
                (
                    [(CONTENT_TYPE, "application/schema+json")],
                    include_str!("../../../schemas/asset.schema.json"),
                )
            }),
        )
        .route(
            "/schemas/zornu.schema.json",
            get(|| async {
                (
                    [(CONTENT_TYPE, "application/schema+json")],
                    include_str!("../../../schemas/zornu.schema.json"),
                )
            }),
        )
        .merge(routes::router())
        .merge(credentials::router())
        .merge(mcp::router());
    #[cfg(not(feature = "embed-ui"))]
    let app = app.route(
        "/",
        get(|| async { "ZORNU HTTP 服务已启动。使用 just serve 启动内嵌工作台。" }),
    );
    #[cfg(feature = "embed-ui")]
    let app = app.fallback(get(assets_embed::serve));
    app.layer(middleware::from_fn(events::loopback))
        .with_state(state)
}

async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let mut response =
        Json(json!({"status":"ok","version":env!("CARGO_PKG_VERSION")})).into_response();
    identify(&state, &mut response);
    response
}

fn identify(state: &AppState, response: &mut axum::response::Response) {
    if let Some(id) = state.inner.instance.get() {
        response.headers_mut().insert(
            discovery::INSTANCE_HEADER,
            id.parse().expect("hex instance ID"),
        );
    }
}

pub async fn serve(listener: TcpListener, home: PathBuf) -> Result<()> {
    let address = listener.local_addr()?;
    let state = AppState::local(home)?;
    onboard::cleanup_stale(state.home(), std::time::Duration::from_secs(1800));
    let sender = state.inner.events.clone();
    let instance = discovery::Instance::register(state.home(), address)?;
    state.inner.address.set(address).expect("new service state");
    state
        .inner
        .instance
        .set(instance.id.clone())
        .expect("new service state");
    let _watcher =
        ProjectWatcher::start(
            state.home(),
            move |event| match events::Notification::project(&event) {
                Ok(record) => {
                    let _ = sender.send(record);
                }
                Err(error) => eprintln!("项目事件序列化失败：{error}"),
            },
        )?;
    let router = router(state.clone()).into_make_service_with_connect_info::<SocketAddr>();
    eprintln!("ZORNU http://{address}");
    let updater = state.clone();
    let check = tokio::spawn(async move {
        // Background checks are best-effort. Explicit check/apply surface errors to the caller.
        let _ = updater.inner.updater.check(true).await;
    });
    let result = axum::serve(listener, router).await;
    check.abort();
    Ok(result?)
}

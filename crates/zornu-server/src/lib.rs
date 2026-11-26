//! Local HTTP entry point for the ZORNU workspace.

use axum::{Json, Router, http::header::CONTENT_TYPE, routing::get};
use serde_json::json;

#[cfg(feature = "embed-ui")]
mod assets_embed;

pub fn router() -> Router {
    let app = Router::new()
        .route(
            "/api/health",
            get(|| async { Json(json!({"status": "ok", "version": env!("CARGO_PKG_VERSION")})) }),
        )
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
        );
    #[cfg(not(feature = "embed-ui"))]
    let app = app.route(
        "/",
        get(|| async { "ZORNU HTTP 服务已启动。使用 just serve 启动内嵌工作台。" }),
    );
    #[cfg(feature = "embed-ui")]
    let app = app.fallback(get(assets_embed::serve));
    app
}

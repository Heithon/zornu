use std::path::Path as FsPath;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Multipart, Path, Query, State},
    http::{HeaderMap, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post},
};
use serde_json::Value;
use zornu_core::db;
use zornu_types::{
    AssetMetadataPatch, AssetUid, CheckpointId, CheckpointRequest, CreateTimelineRequest,
    DesktopSettingsPatch, FeedbackAnchor, FeedbackQuery, InspectRequest, LaunchEntryRequest,
    ProjectIndexRequest, RegisterRequest, RevealAssetRequest, RevealSystemPathRequest, SafeRelPath,
    SearchRequest, SetPrimaryPreviewRequest, StageAssetRequest, TagsRequest, ToolCall,
    UpdateFeedbackStatusRequest, UpdateTimelineRequest,
};

use crate::{
    AppState, asset_ops,
    error::{HttpError, HttpResult},
    events::require_ui,
    mcp, media, onboard,
};

pub(crate) fn router() -> Router<AppState> {
    let controls = Router::new()
        .route("/api/projects/{id}/entries/{entry_id}/launch", post(launch))
        .route("/api/projects/{id}/entries/{entry_id}/stop", post(stop))
        .route("/api/projects/{id}/reveal", post(reveal_project_path))
        .route("/api/update/check", post(check_update))
        .route("/api/update/apply", post(apply_update))
        .route(
            "/api/settings/desktop",
            get(desktop_settings).post(update_desktop_settings),
        )
        .route("/api/settings/reveal", post(reveal_system_path))
        .route("/api/assets/{uid}/package", delete(delete_asset))
        .route("/api/assets/{uid}/metadata", post(update_asset_metadata))
        .route("/api/assets/{uid}/reveal", post(reveal_asset))
        .route(
            "/api/assets/{uid}/primary-preview",
            post(set_primary_preview),
        )
        .route(
            "/api/assets/{uid}/previews",
            post(upload_asset_preview).layer(DefaultBodyLimit::max(28 * 1024 * 1024)),
        )
        .route(
            "/api/assets/{uid}/previews/{name}",
            delete(delete_asset_preview),
        )
        .route(
            "/api/assets/import-upload",
            post(import_archive_upload).layer(DefaultBodyLimit::max(256 * 1024 * 1024)),
        )
        .route_layer(middleware::from_fn(require_ui));
    Router::new()
        .route("/api/assets", get(list_assets).post(register))
        .route("/api/assets/search", post(search))
        .route("/api/assets/stats", post(asset_stats))
        .route("/api/assets/import", post(import_archive))
        .route("/api/assets/{uid}", get(inspect))
        .route("/api/assets/{uid}/detail", get(asset_detail))
        .route("/api/assets/{uid}/guide", get(guide))
        .route("/api/assets/{uid}/archive", get(export_archive))
        .route("/api/assets/{uid}/preview", get(asset_preview))
        .route(
            "/api/assets/{uid}/extra-previews/{name}",
            get(asset_extra_preview),
        )
        .route("/api/assets/{uid}/files/{*rel}", get(asset_file))
        .route("/api/tags", get(tags))
        .route("/api/projects", get(projects).post(index))
        .route("/api/projects/{id}", get(project))
        .route("/api/projects/{id}/assets", post(stage))
        .route("/api/projects/{id}/assets/{uid}", delete(unstage))
        .route("/api/projects/{id}/timelines", post(create_timeline))
        .route(
            "/api/projects/{id}/timelines/{tl_id}",
            patch(update_timeline).delete(delete_timeline),
        )
        .route("/api/projects/{id}/checkpoints", post(push))
        .route("/api/projects/{id}/checkpoints/{cp}/read", post(mark_read))
        .route(
            "/api/projects/{id}/feedback",
            get(notes).post(resolve_notes),
        )
        .route(
            "/api/projects/{id}/feedback/{note_id}",
            patch(update_feedback_status).delete(delete_feedback),
        )
        .route(
            "/api/projects/{id}/checkpoints/{cp}/feedback-status",
            post(set_checkpoint_feedback_status),
        )
        .route(
            "/api/projects/{id}/checkpoints/{cp}/feedback",
            post(feedback)
                // Two PNGs with a longest edge of 1920px (raw RGBA can exceed 14 MiB each).
                .layer(DefaultBodyLimit::max(40 * 1024 * 1024)),
        )
        .route("/api/projects/{id}/files/{*rel}", get(file))
        .route("/api/projects/{id}/media-probe/{*rel}", get(media_probe))
        .route("/api/update", get(update))
        .merge(onboard::router())
        .merge(controls)
}

async fn execute(state: &AppState, request: ToolCall) -> HttpResult<Json<Value>> {
    Ok(Json(mcp::execute(state, request).await?))
}

async fn list_assets(
    State(state): State<AppState>,
    Query(q): Query<SearchRequest>,
) -> HttpResult<Json<Value>> {
    execute(&state, ToolCall::Search(q)).await
}

async fn search(
    State(state): State<AppState>,
    Json(q): Json<SearchRequest>,
) -> HttpResult<Json<Value>> {
    execute(&state, ToolCall::Search(q)).await
}

async fn asset_stats(
    State(state): State<AppState>,
    Json(q): Json<SearchRequest>,
) -> HttpResult<Json<Value>> {
    Ok(Json(
        mcp::with_db(&state, move |home| {
            Ok(serde_json::to_value(db::stats(
                &db::open_in(home)?,
                &mcp::search_query(q),
            )?)?)
        })
        .await?,
    ))
}

async fn register(
    State(state): State<AppState>,
    Json(q): Json<RegisterRequest>,
) -> HttpResult<Json<Value>> {
    execute(&state, ToolCall::Register(q)).await
}

async fn export_archive(
    State(state): State<AppState>,
    Path(uid): Path<AssetUid>,
) -> HttpResult<Response> {
    use axum::http::header;
    let download = format!("attachment; filename=\"{}.zornu.zip\"", uid.as_str());
    let (file, length, dir) = state
        .with_store(move |store| {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("bundle.zornu.zip");
            store.export_archive(&uid, &path)?;
            let file = std::fs::File::open(path)?;
            let length = file.metadata()?.len();
            Ok((file, length, dir))
        })
        .await?;
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_DISPOSITION, download)
        .header(header::CONTENT_LENGTH, length)
        .body(media::file_body(
            tokio::fs::File::from_std(file),
            length,
            dir,
        ))
        .expect("validated asset identifier"))
}

async fn import_archive(
    State(state): State<AppState>,
    Json(q): Json<zornu_types::ArchiveImportRequest>,
) -> HttpResult<impl IntoResponse> {
    let available = tokio::task::spawn_blocking(zornu_worker::runtime::probe)
        .await
        .map_err(anyhow::Error::from)?
        .map_err(anyhow::Error::from)?;
    Ok(Json(
        state
            .with_store(move |s| s.import_archive(FsPath::new(&q.archive_path), &available))
            .await?,
    ))
}

async fn import_archive_upload(
    State(state): State<AppState>,
    mut form: Multipart,
) -> HttpResult<impl IntoResponse> {
    let mut uploaded = None;
    while let Some(field) = form
        .next_field()
        .await
        .map_err(|e| HttpError(e.status(), e.body_text()))?
    {
        if field.name() == Some("file") {
            let bytes = field
                .bytes()
                .await
                .map_err(|e| HttpError(e.status(), e.body_text()))?;
            uploaded = Some(bytes);
            break;
        }
    }
    let bytes = uploaded.ok_or_else(|| HttpError::bad("缺少分享包文件字段 file"))?;
    let available = tokio::task::spawn_blocking(zornu_worker::runtime::probe)
        .await
        .map_err(anyhow::Error::from)?
        .map_err(anyhow::Error::from)?;
    let report = state
        .with_store(move |s| {
            let dir = tempfile::tempdir()?;
            let zip_path = dir.path().join("upload.zornu.zip");
            std::fs::write(&zip_path, &bytes)?;
            s.import_archive(&zip_path, &available)
        })
        .await?;
    Ok(Json(report))
}

async fn inspect(
    State(state): State<AppState>,
    Path(uid): Path<AssetUid>,
) -> HttpResult<Json<Value>> {
    execute(
        &state,
        ToolCall::Inspect(InspectRequest { uid, level: None }),
    )
    .await
}

async fn guide(
    State(state): State<AppState>,
    Path(uid): Path<AssetUid>,
) -> HttpResult<Json<Value>> {
    execute(
        &state,
        ToolCall::Inspect(InspectRequest {
            uid,
            level: Some(zornu_types::InspectLevel::L2),
        }),
    )
    .await
}

async fn tags(
    State(state): State<AppState>,
    Query(q): Query<TagsRequest>,
) -> HttpResult<Json<Value>> {
    execute(&state, ToolCall::TagsList(q)).await
}

async fn index(
    State(state): State<AppState>,
    Json(q): Json<ProjectIndexRequest>,
) -> HttpResult<Json<Value>> {
    execute(&state, ToolCall::ProjectIndex(q)).await
}

async fn projects(State(state): State<AppState>) -> HttpResult<impl IntoResponse> {
    Ok(Json(state.with_store(|s| s.list_projects()).await?))
}

async fn project(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> HttpResult<impl IntoResponse> {
    Ok(Json(state.with_store(move |s| s.project_by_id(&id)).await?))
}

async fn stage(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(q): Json<StageAssetRequest>,
) -> HttpResult<StatusCode> {
    state
        .with_store(move |store| {
            let project = store.project_by_id(&id)?;
            store.stage_asset(
                FsPath::new(&project.workspace_dir),
                &q.uid,
                q.note.as_deref(),
            )
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unstage(
    State(state): State<AppState>,
    Path((id, uid)): Path<(String, AssetUid)>,
) -> HttpResult<StatusCode> {
    state
        .with_store(move |store| {
            let project = store.project_by_id(&id)?;
            store.unstage_asset(FsPath::new(&project.workspace_dir), &uid)
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_timeline(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(q): Json<CreateTimelineRequest>,
) -> HttpResult<impl IntoResponse> {
    let timeline = state
        .with_store(move |store| {
            let project = store.project_by_id(&id)?;
            store.create_timeline(FsPath::new(&project.workspace_dir), &q.name)
        })
        .await?;
    Ok((StatusCode::CREATED, Json(timeline)))
}

async fn update_timeline(
    State(state): State<AppState>,
    Path((id, tl_id)): Path<(String, String)>,
    Json(q): Json<UpdateTimelineRequest>,
) -> HttpResult<impl IntoResponse> {
    let timeline = state
        .with_store(move |store| {
            let project = store.project_by_id(&id)?;
            store.update_timeline(
                FsPath::new(&project.workspace_dir),
                &tl_id,
                q.name.as_deref(),
                q.archived,
            )
        })
        .await?;
    Ok(Json(timeline))
}

async fn delete_timeline(
    State(state): State<AppState>,
    Path((id, tl_id)): Path<(String, String)>,
) -> HttpResult<StatusCode> {
    state
        .with_store(move |store| {
            let project = store.project_by_id(&id)?;
            store.delete_timeline(FsPath::new(&project.workspace_dir), &tl_id)
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn push(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(q): Json<CheckpointRequest>,
) -> HttpResult<impl IntoResponse> {
    let (checkpoint, _) = state
        .with_store(move |store| {
            let project = store.project_by_id(&id)?;
            store.push_checkpoint_in(
                FsPath::new(&project.workspace_dir),
                q.timeline.as_deref(),
                &q.title,
                &q.summary,
                q.items,
                q.entries,
            )
        })
        .await?;
    Ok((StatusCode::CREATED, Json(checkpoint)))
}

async fn mark_read(
    State(state): State<AppState>,
    Path((id, cp)): Path<(String, CheckpointId)>,
) -> HttpResult<StatusCode> {
    state
        .with_store(move |s| s.mark_project_read(&id, &cp))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn notes(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<FeedbackQuery>,
) -> HttpResult<impl IntoResponse> {
    if q.mark_resolved {
        return Err(HttpError::bad("请使用 POST 解决批注"));
    }
    Ok(Json(
        state
            .with_store(move |s| s.pull_feedback(&id, q.checkpoint_id.as_ref(), false))
            .await?,
    ))
}

async fn resolve_notes(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(q): Json<FeedbackQuery>,
) -> HttpResult<impl IntoResponse> {
    Ok(Json(
        state
            .with_store(move |s| s.pull_feedback(&id, q.checkpoint_id.as_ref(), q.mark_resolved))
            .await?,
    ))
}

async fn update_feedback_status(
    State(state): State<AppState>,
    Path((id, note_id)): Path<(String, String)>,
    Json(q): Json<UpdateFeedbackStatusRequest>,
) -> HttpResult<impl IntoResponse> {
    Ok(Json(
        state
            .with_store(move |s| s.update_feedback_status(&id, &note_id, q.status))
            .await?,
    ))
}

async fn set_checkpoint_feedback_status(
    State(state): State<AppState>,
    Path((id, cp)): Path<(String, CheckpointId)>,
    Json(q): Json<UpdateFeedbackStatusRequest>,
) -> HttpResult<impl IntoResponse> {
    Ok(Json(
        state
            .with_store(move |s| s.set_checkpoint_feedback_status(&id, &cp, q.status))
            .await?,
    ))
}

async fn delete_feedback(
    State(state): State<AppState>,
    Path((id, note_id)): Path<(String, String)>,
) -> HttpResult<StatusCode> {
    state
        .with_store(move |s| s.delete_feedback(&id, &note_id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Default)]
struct Upload {
    item: Option<String>,
    anchor: Option<FeedbackAnchor>,
    note: Option<String>,
    expected_seq: Option<u32>,
    raw: Option<Bytes>,
    marked: Option<Bytes>,
}

impl Upload {
    async fn parse(mut form: Multipart) -> HttpResult<Self> {
        let mut fields = Upload::default();
        while let Some(field) = form
            .next_field()
            .await
            .map_err(|e| HttpError(e.status(), e.body_text()))?
        {
            let field_name = field.name().unwrap_or("").to_owned();
            let data = field
                .bytes()
                .await
                .map_err(|e| HttpError(e.status(), e.body_text()))?;
            let text =
                || std::str::from_utf8(&data).map_err(|_| HttpError::bad("文本字段须使用 UTF-8"));
            match field_name.as_str() {
                "item_id" if fields.item.is_none() => fields.item = Some(text()?.to_owned()),
                "anchor_json" if fields.anchor.is_none() => {
                    fields.anchor = Some(
                        serde_json::from_slice(&data)
                            .map_err(|_| HttpError::bad("批注锚点格式无效"))?,
                    )
                }
                "note" if fields.note.is_none() => fields.note = Some(text()?.to_owned()),
                "expected_seq" if fields.expected_seq.is_none() => {
                    let parsed = text()?
                        .trim()
                        .parse::<u32>()
                        .ok()
                        .filter(|&n| n >= 1)
                        .ok_or_else(|| HttpError::bad("批注序号无效"))?;
                    fields.expected_seq = Some(parsed);
                }
                "raw.png" if fields.raw.is_none() => fields.raw = Some(data),
                "marked.png" if fields.marked.is_none() => fields.marked = Some(data),
                _ => return Err(HttpError::bad("未知或重复的批注字段")),
            }
        }
        Ok(fields)
    }
}

async fn feedback(
    State(state): State<AppState>,
    Path((id, cp)): Path<(String, CheckpointId)>,
    form: Multipart,
) -> HttpResult<impl IntoResponse> {
    let upload = Upload::parse(form).await?;
    let item = upload.item.ok_or_else(|| HttpError::bad("缺少 item_id"))?;
    let anchor = upload
        .anchor
        .ok_or_else(|| HttpError::bad("缺少 anchor_json"))?;
    let note = upload.note.ok_or_else(|| HttpError::bad("缺少 note"))?;
    let expected_seq = upload.expected_seq;
    let images = match (upload.raw, upload.marked) {
        (Some(raw), Some(marked)) => Some((raw, marked)),
        (None, None) => None,
        _ => return Err(HttpError::bad("原帧和标注图须成对上传")),
    };
    let result = state
        .with_store(move |s| {
            s.add_feedback(zornu_core::feedback::NewFeedback {
                project: &id,
                checkpoint: &cp,
                item_id: &item,
                anchor: &anchor,
                note: &note,
                images: images
                    .as_ref()
                    .map(|(raw, marked)| (raw.as_ref(), marked.as_ref())),
                expected_seq,
            })
        })
        .await?;
    Ok((StatusCode::CREATED, Json(result)))
}

async fn file(
    State(state): State<AppState>,
    Path((id, rel)): Path<(String, SafeRelPath)>,
    headers: HeaderMap,
) -> HttpResult<Response> {
    let root = state
        .with_store(move |s| Ok(s.project_by_id(&id)?.workspace_dir))
        .await?;
    Ok(media::response(root, rel, &headers).await)
}

async fn media_probe(
    State(state): State<AppState>,
    Path((id, rel)): Path<(String, SafeRelPath)>,
) -> HttpResult<Response> {
    let root = state
        .with_store(move |s| Ok(s.project_by_id(&id)?.workspace_dir))
        .await?;
    let probed =
        tokio::task::spawn_blocking(move || media::probe_video_meta(FsPath::new(&root), &rel))
            .await
            .map_err(anyhow::Error::from)?;
    match probed {
        Ok(meta) => Ok(Json(meta).into_response()),
        Err(err) => Ok(media::io_response(&err)),
    }
}

/// 资产封面缩略图：优先读取用户手动指定的主图（含补充例图），否则回退至包内 `previews/` 默认封面。
async fn asset_preview(
    State(state): State<AppState>,
    Path(uid): Path<AssetUid>,
    headers: HeaderMap,
) -> HttpResult<Response> {
    let uid_for_dir = uid.clone();
    let asset_dir = state
        .with_store(move |s| s.asset_directory(&uid_for_dir))
        .await?;
    let home = state.home().to_owned();
    let resolved = tokio::task::spawn_blocking(move || {
        asset_ops::resolve_cover_target(&home, &uid, &asset_dir)
    })
    .await
    .map_err(anyhow::Error::from)?;
    match resolved {
        Ok((root, rel)) => Ok(media::response(root, rel, &headers).await),
        Err(err) => Ok(media::io_response(&err)),
    }
}

async fn asset_detail(
    State(state): State<AppState>,
    Path(uid): Path<AssetUid>,
) -> HttpResult<impl IntoResponse> {
    let uid_for_dir = uid.clone();
    let asset_dir = state
        .with_store(move |s| s.asset_directory(&uid_for_dir))
        .await?;
    let home = state.home().to_owned();
    let detail =
        tokio::task::spawn_blocking(move || asset_ops::build_detail(&home, &uid, &asset_dir))
            .await
            .map_err(anyhow::Error::from)??;
    Ok(Json(detail))
}

async fn asset_extra_preview(
    State(state): State<AppState>,
    Path((uid, name)): Path<(AssetUid, String)>,
    headers: HeaderMap,
) -> HttpResult<Response> {
    let uid_for_dir = uid.clone();
    let _ = state
        .with_store(move |s| s.asset_directory(&uid_for_dir))
        .await?;
    Ok(asset_ops::serve_extra_preview(state.home(), &uid, &name, &headers).await)
}

async fn delete_asset(
    State(state): State<AppState>,
    Path(uid): Path<AssetUid>,
) -> HttpResult<StatusCode> {
    let uid_for_store = uid.clone();
    state
        .with_store(move |s| s.delete_asset(&uid_for_store))
        .await?;
    let home = state.home().to_owned();
    tokio::task::spawn_blocking(move || asset_ops::cleanup_cover_dir(&home, &uid))
        .await
        .map_err(anyhow::Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn update_asset_metadata(
    State(state): State<AppState>,
    Path(uid): Path<AssetUid>,
    Json(patch): Json<AssetMetadataPatch>,
) -> HttpResult<impl IntoResponse> {
    let updated = state
        .with_store(move |s| s.update_asset(&uid, &patch))
        .await?;
    Ok(Json(updated))
}

async fn reveal_asset(
    State(state): State<AppState>,
    Path(uid): Path<AssetUid>,
    Json(req): Json<RevealAssetRequest>,
) -> HttpResult<impl IntoResponse> {
    let asset_dir = state.with_store(move |s| s.asset_directory(&uid)).await?;
    let receipt = tokio::task::spawn_blocking(move || {
        asset_ops::reveal_in_file_manager(&asset_dir, req.rel_path.as_ref())
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(receipt))
}

async fn reveal_system_path(
    State(state): State<AppState>,
    Json(req): Json<RevealSystemPathRequest>,
) -> HttpResult<impl IntoResponse> {
    let home = state.home().to_owned();
    let receipt =
        tokio::task::spawn_blocking(move || asset_ops::reveal_system_target(&home, req.target))
            .await
            .map_err(anyhow::Error::from)??;
    Ok(Json(receipt))
}

async fn reveal_project_path(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<RevealAssetRequest>,
) -> HttpResult<impl IntoResponse> {
    let project = state.with_store(move |s| s.project_by_id(&id)).await?;
    let receipt = tokio::task::spawn_blocking(move || {
        asset_ops::reveal_in_file_manager(
            FsPath::new(&project.workspace_dir),
            req.rel_path.as_ref(),
        )
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(receipt))
}

async fn set_primary_preview(
    State(state): State<AppState>,
    Path(uid): Path<AssetUid>,
    Json(req): Json<SetPrimaryPreviewRequest>,
) -> HttpResult<impl IntoResponse> {
    let uid_for_dir = uid.clone();
    let asset_dir = state
        .with_store(move |s| s.asset_directory(&uid_for_dir))
        .await?;
    let home = state.home().to_owned();
    let detail = tokio::task::spawn_blocking(move || {
        asset_ops::set_primary(&home, &uid, &asset_dir, &req.key)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(detail))
}

async fn upload_asset_preview(
    State(state): State<AppState>,
    Path(uid): Path<AssetUid>,
    mut form: Multipart,
) -> HttpResult<impl IntoResponse> {
    let mut file_name = String::from("preview.png");
    let mut file_bytes = None;
    let mut make_primary = false;
    while let Some(field) = form
        .next_field()
        .await
        .map_err(|e| HttpError(e.status(), e.body_text()))?
    {
        match field.name() {
            Some("file") => {
                if let Some(n) = field.file_name() {
                    file_name = n.to_owned();
                }
                file_bytes = Some(
                    field
                        .bytes()
                        .await
                        .map_err(|e| HttpError(e.status(), e.body_text()))?,
                );
            }
            Some("set_primary") => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| HttpError(e.status(), e.body_text()))?;
                make_primary = text.trim().eq_ignore_ascii_case("true") || text.trim() == "1";
            }
            _ => {}
        }
    }
    let bytes = file_bytes.ok_or_else(|| HttpError::bad("缺少例图文件字段 file"))?;
    let uid_for_dir = uid.clone();
    let asset_dir = state
        .with_store(move |s| s.asset_directory(&uid_for_dir))
        .await?;
    let home = state.home().to_owned();
    let detail = tokio::task::spawn_blocking(move || {
        asset_ops::save_extra_preview(&home, &uid, &asset_dir, &file_name, &bytes, make_primary)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok((StatusCode::CREATED, Json(detail)))
}

async fn delete_asset_preview(
    State(state): State<AppState>,
    Path((uid, name)): Path<(AssetUid, String)>,
) -> HttpResult<impl IntoResponse> {
    let uid_for_dir = uid.clone();
    let asset_dir = state
        .with_store(move |s| s.asset_directory(&uid_for_dir))
        .await?;
    let home = state.home().to_owned();
    let detail = tokio::task::spawn_blocking(move || {
        asset_ops::remove_extra_preview(&home, &uid, &asset_dir, &name)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(detail))
}

/// 资产包内的预览图与载荷只读流，与项目媒体共用目录围栏与 Range 处理。
async fn asset_file(
    State(state): State<AppState>,
    Path((uid, rel)): Path<(AssetUid, SafeRelPath)>,
    headers: HeaderMap,
) -> HttpResult<Response> {
    let root = state
        .with_store(move |s| Ok(s.asset_directory(&uid)?.to_string_lossy().into_owned()))
        .await?;
    Ok(media::response(root, rel, &headers).await)
}

async fn launch(
    State(state): State<AppState>,
    Path((id, entry_id)): Path<(String, String)>,
    Json(req): Json<LaunchEntryRequest>,
) -> HttpResult<impl IntoResponse> {
    let project = state.with_store(move |s| s.project_by_id(&id)).await?;
    let entry = project
        .manifest
        .entries
        .into_iter()
        .find(|entry| match entry {
            zornu_types::ProjectEntry::File { id, .. }
            | zornu_types::ProjectEntry::Command { id, .. } => id == &entry_id,
        })
        .ok_or_else(|| HttpError(StatusCode::NOT_FOUND, "项目没有此入口".into()))?;
    if project.workspace_dir != req.workspace_dir || entry != req.entry {
        return Err(HttpError(
            StatusCode::CONFLICT,
            "项目入口已变更，请刷新确认最新命令后再运行".into(),
        ));
    }
    let receipt = tokio::task::spawn_blocking(move || {
        state.inner.launcher.launch(
            &project.manifest.project_id,
            FsPath::new(&project.workspace_dir),
            &entry,
        )
    })
    .await
    .map_err(anyhow::Error::from)?
    .map_err(anyhow::Error::from)?;
    Ok(Json(receipt))
}

async fn stop(
    State(state): State<AppState>,
    Path((id, entry_id)): Path<(String, String)>,
) -> HttpResult<impl IntoResponse> {
    let receipt = tokio::task::spawn_blocking(move || state.inner.launcher.stop(&id, &entry_id))
        .await
        .map_err(anyhow::Error::from)?
        .map_err(anyhow::Error::from)?;
    Ok(Json(receipt))
}

/// 侧栏打开时调用的自动检查：严格遵守 config.toml 中的 check_updates = false。
async fn update(State(state): State<AppState>) -> HttpResult<impl IntoResponse> {
    Ok(Json(
        state
            .inner
            .updater
            .check(true)
            .await
            .map_err(anyhow::Error::from)?,
    ))
}

/// 用户在侧栏或 Spotlight 显式点击「检查更新」时触发的实时检查（绕过 12 小时本地缓存）。
async fn check_update(State(state): State<AppState>) -> HttpResult<impl IntoResponse> {
    Ok(Json(
        state
            .inner
            .updater
            .refresh()
            .await
            .map_err(anyhow::Error::from)?,
    ))
}

async fn apply_update(State(state): State<AppState>) -> HttpResult<impl IntoResponse> {
    Ok(Json(
        state
            .inner
            .updater
            .apply()
            .await
            .map_err(anyhow::Error::from)?,
    ))
}

async fn desktop_settings(State(state): State<AppState>) -> HttpResult<impl IntoResponse> {
    let port = state
        .inner
        .address
        .get()
        .map_or(4260, std::net::SocketAddr::port);
    let home = state.home().to_owned();
    let settings =
        tokio::task::spawn_blocking(move || crate::desktop::status(&home, port, None, None))
            .await
            .map_err(anyhow::Error::from)??;
    Ok(Json(settings))
}

async fn update_desktop_settings(
    State(state): State<AppState>,
    Json(patch): Json<DesktopSettingsPatch>,
) -> HttpResult<impl IntoResponse> {
    let port = state
        .inner
        .address
        .get()
        .map_or(4260, std::net::SocketAddr::port);
    let home = state.home().to_owned();
    let settings =
        tokio::task::spawn_blocking(move || crate::desktop::apply(&home, port, &patch, None, None))
            .await
            .map_err(anyhow::Error::from)??;
    Ok(Json(settings))
}

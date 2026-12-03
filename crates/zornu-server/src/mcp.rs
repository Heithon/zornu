//! Nine asset and project tools, shared by local callers and both MCP transports.
mod http;
mod protocol;
mod remote;
mod session;
mod stdio;

pub use http::router;
pub use stdio::run as run_stdio;

use std::{future::Future, path::Path};

use anyhow::Result;
use serde_json::{Value, to_value};
use zornu_core::db;
use zornu_types::{
    AssetFilter, CheckoutReceipt, InspectLevel, ProjectFeedback, SearchRequest, Selection, ToolCall,
};

use crate::AppState;

pub(crate) fn search_query(request: SearchRequest) -> db::AssetQuery {
    let mut filters = request.filters.unwrap_or_default();
    if let Some(role) = request.role {
        filters.push(AssetFilter::Role(Selection::Is(role)));
    }
    if let Some(form) = request.form {
        filters.push(AssetFilter::Form(Selection::Is(form)));
    }
    if let Some(modality) = request.modality {
        filters.push(AssetFilter::Modality(Selection::Is(modality)));
    }
    if let Some(category) = request.category {
        filters.push(AssetFilter::Category(Selection::Is(category)));
    }
    if let Some(tags) = request.tags {
        filters.push(AssetFilter::Tags(Selection::All(tags)));
    }
    db::AssetQuery {
        text: request.query.unwrap_or_default(),
        filters,
        match_mode: request.match_mode.unwrap_or_default(),
        limit: request
            .limit
            .unwrap_or_else(|| db::AssetQuery::default().limit),
        offset: request.offset.unwrap_or_default(),
    }
}

pub(crate) async fn with_db<F>(state: &AppState, action: F) -> Result<Value>
where
    F: FnOnce(&Path) -> Result<Value> + Send + 'static,
{
    let home = state.home().to_owned();
    tokio::task::spawn_blocking(move || action(&home)).await?
}

pub async fn execute(state: &AppState, request: ToolCall) -> Result<Value> {
    let value = match request {
        ToolCall::Search(q) => {
            return with_db(state, move |home| {
                Ok(to_value(db::search(
                    &db::open_in(home)?,
                    &search_query(q),
                )?)?)
            })
            .await;
        }
        ToolCall::TagsList(q) => {
            return with_db(state, move |home| {
                Ok(to_value(db::list_tags(
                    &db::open_in(home)?,
                    q.facet,
                    true,
                )?)?)
            })
            .await;
        }
        ToolCall::Inspect(q) => match q.level.unwrap_or_default() {
            InspectLevel::L1 => serde_json::from_str(
                &state
                    .with_store(move |s| s.asset_manifest_text(&q.uid))
                    .await?,
            )?,
            InspectLevel::L2 => {
                Value::String(state.with_store(move |s| s.read_guide(&q.uid)).await?)
            }
        },
        ToolCall::Register(q) => to_value(
            state
                .with_store(move |s| s.register(Path::new(&q.folder_path)))
                .await?,
        )?,
        ToolCall::Checkout(q) => to_value(
            state
                .with_store(move |s| {
                    let hash = s.checkout_asset(
                        Path::new(&q.project_dir),
                        &q.asset_uid,
                        &q.dest_rel_path,
                        q.note.as_deref(),
                        q.force.unwrap_or(false),
                    )?;
                    Ok(CheckoutReceipt {
                        uid: q.asset_uid,
                        copied_to: q.dest_rel_path,
                        source_hash: hash,
                    })
                })
                .await?,
        )?,
        ToolCall::ProjectIndex(q) => to_value(
            state
                .with_store(move |s| {
                    s.index_project(Path::new(&q.project_dir), q.name.as_deref(), q.project_type)
                })
                .await?,
        )?,
        ToolCall::ProjectPush(q) => {
            state
                .with_store(move |s| {
                    let (cp, tl) = s.push_checkpoint_in(
                        Path::new(&q.project_dir),
                        q.timeline.as_deref(),
                        &q.title,
                        &q.summary,
                        q.items,
                        q.entries,
                    )?;
                    let mut val = to_value(cp)?;
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert("timeline_id".to_owned(), Value::String(tl.id));
                        obj.insert("timeline_name".to_owned(), Value::String(tl.name));
                    }
                    Ok(val)
                })
                .await?
        }
        ToolCall::PullFeedback(q) => to_value(
            state
                .with_store(move |s| {
                    let project = s.project_by_dir(Path::new(&q.project_dir))?;
                    let feedback = s.pull_feedback(
                        &project.manifest.project_id,
                        q.checkpoint_id.as_ref(),
                        q.mark_resolved.unwrap_or(false),
                    )?;
                    Ok(ProjectFeedback {
                        workspace_dir: project.workspace_dir,
                        feedback,
                    })
                })
                .await?,
        )?,
        ToolCall::Connector(q) => return state.connector(q).await,
    };
    Ok(value)
}

async fn connect(state: &AppState, tool: &mut ToolCall) -> Result<Option<remote::Remote>> {
    let Some(endpoint) = crate::local_endpoint(state.home()).await? else {
        return Ok(None);
    };
    // Relative paths belong to the calling process, even when a service is online.
    let path = match tool {
        ToolCall::Register(q) => Some(&mut q.folder_path),
        ToolCall::Checkout(q) => Some(&mut q.project_dir),
        ToolCall::ProjectIndex(q) => Some(&mut q.project_dir),
        ToolCall::ProjectPush(q) => Some(&mut q.project_dir),
        ToolCall::PullFeedback(q) => Some(&mut q.project_dir),
        ToolCall::Connector(zornu_types::ConnectorRequest::Call(q)) => Some(&mut q.project_dir),
        ToolCall::Search(_)
        | ToolCall::Inspect(_)
        | ToolCall::TagsList(_)
        | ToolCall::Connector(
            zornu_types::ConnectorRequest::CredDefine(_)
            | zornu_types::ConnectorRequest::CredPrompt(_),
        ) => None,
    };
    if let Some(path) = path {
        *path = std::path::absolute(&*path)?
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("项目路径无法编码为 UTF-8"))?;
    }
    match remote::Remote::connect(endpoint).await {
        Ok(remote) => Ok(Some(remote)),
        Err(err) => {
            // Discovery and initialization do not dispatch the tool. If the owner exited
            // in between, it is still safe to execute the request once in this process.
            if crate::local_endpoint(state.home()).await?.is_none() {
                Ok(None)
            } else {
                Err(err)
            }
        }
    }
}

async fn dispatch(
    state: &AppState,
    mut tool: ToolCall,
    forward: bool,
    cancelled: impl Future<Output = ()>,
) -> Option<Result<Value>> {
    let mut remote = None;
    let work = async {
        if forward {
            remote = connect(state, &mut tool).await?;
        }
        match &remote {
            Some(server) => server.call(tool).await,
            None => execute(state, tool).await,
        }
    };
    let result = tokio::select! {
        biased;
        () = cancelled => None,
        result = work => Some(result),
    };
    if let Some(server) = remote {
        server.close().await;
    }
    result
}

pub async fn call(state: &AppState, tool: ToolCall) -> Result<Value> {
    dispatch(state, tool, true, std::future::pending())
        .await
        .expect("standalone CLI call has no cancellation signal")
}

use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{StatusCode, header, uri::Authority},
    middleware::Next,
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures_util::stream;
use serde::Serialize;
use tokio::sync::broadcast;
use zornu_types::ProjectEvent;

use crate::AppState;

pub(crate) async fn loopback(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let local = host
        .and_then(|h| h.parse::<Authority>().ok())
        .is_some_and(|a| {
            let host = a.host();
            host.eq_ignore_ascii_case("localhost")
                || host
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
    let same_origin = headers.get(header::ORIGIN).is_none_or(|origin| {
        origin
            .to_str()
            .ok()
            .and_then(|s| s.strip_prefix("http://"))
            .is_some_and(|value| Some(value) == host)
    });
    if !peer.ip().is_loopback() || !local || !same_origin {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(request).await
}

pub(crate) async fn require_ui(request: Request, next: Next) -> Response {
    if request
        .headers()
        .get("x-zornu-ui")
        .is_none_or(|value| value != "1")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(request).await
}

#[derive(Clone)]
pub(crate) struct Notification {
    name: &'static str,
    data: String,
}

impl Notification {
    pub(crate) fn new<T: Serialize>(name: &'static str, value: &T) -> serde_json::Result<Self> {
        Ok(Self {
            name,
            data: serde_json::to_string(value)?,
        })
    }

    pub(crate) fn project(event: &ProjectEvent) -> serde_json::Result<Self> {
        let name = match event {
            ProjectEvent::ProjectUpdated { .. } => "project_updated",
            ProjectEvent::CheckpointPushed { .. } => "checkpoint_pushed",
            ProjectEvent::FeedbackChanged { .. } => "feedback_changed",
            ProjectEvent::ProjectIndexError { .. } => "project_index_error",
        };
        Self::new(name, event)
    }
}

struct Subscription {
    receiver: broadcast::Receiver<Notification>,
    workbench_count: Option<Arc<AtomicUsize>>,
}
impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(count) = &self.workbench_count {
            count.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

pub(crate) async fn subscribe(State(state): State<AppState>, uri: axum::http::Uri) -> Response {
    let receiver = state.inner.events.subscribe();
    let workbench_count = (uri.query() == Some("client=workbench")).then(|| {
        let count = state.inner.workbenches.clone();
        count.fetch_add(1, Ordering::SeqCst);
        count
    });
    let stream = stream::unfold(
        Subscription {
            receiver,
            workbench_count,
        },
        |mut sub| async move {
            let event = match sub.receiver.recv().await {
                Ok(record) => Event::default().event(record.name).data(record.data),
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    Event::default().event("resync").data("{}")
                }
                Err(broadcast::error::RecvError::Closed) => return None,
            };
            Some((Ok::<_, std::convert::Infallible>(event), sub))
        },
    );
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

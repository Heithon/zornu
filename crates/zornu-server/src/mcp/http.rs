use super::{
    protocol::{self, Message, error, initialized, parse},
    session::{Close, Session},
};
use crate::AppState;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Extension, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const SESSION: &str = "mcp-session-id";
const VERSION: &str = "mcp-protocol-version";

#[derive(Default)]
struct Sessions(Mutex<HashMap<String, (Session, Instant)>>);

fn named_session(headers: &HeaderMap) -> Option<&str> {
    headers.get(SESSION)?.to_str().ok()
}

impl Sessions {
    fn new_session(&self) -> Result<String, StatusCode> {
        let mut random = [0; 24];
        getrandom::fill(&mut random).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let key = random
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let mut sessions = self.0.lock().expect("sessions lock");
        sessions.retain(|_, (session, seen)| {
            seen.elapsed() < Duration::from_secs(1800) || session.active()
        });
        sessions.insert(key.clone(), (Session::default(), Instant::now()));
        Ok(key)
    }

    fn lookup(&self, headers: &HeaderMap) -> Result<Session, StatusCode> {
        let key = named_session(headers).ok_or(StatusCode::BAD_REQUEST)?;
        let mut sessions = self.0.lock().expect("sessions lock");
        let (session, seen) = sessions.get_mut(key).ok_or(StatusCode::NOT_FOUND)?;
        *seen = Instant::now();
        Ok(session.clone())
    }
}

async fn receive(
    State(state): State<AppState>,
    Extension(sessions): Extension<Arc<Sessions>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, StatusCode> {
    if let Some(version) = headers.get(VERSION)
        && !protocol::SUPPORTED.contains(&version.to_str().unwrap_or(""))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let content_type = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if content_type.split(';').next().map(str::trim) != Some("application/json") {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let message = parse(&body);
    if let Message::Initialize { id, version } = message {
        if named_session(&headers).is_some() {
            return Err(StatusCode::BAD_REQUEST);
        }
        let key = sessions.new_session()?;
        let mut response = Json(initialized(id, version)).into_response();
        response.headers_mut().insert(
            SESSION,
            HeaderValue::from_str(&key).expect("hex session id"),
        );
        crate::identify(&state, &mut response);
        return Ok(response);
    }
    if let Message::Reply(ref reply) = message
        && reply["id"].is_null()
        && !reply["error"].is_null()
    {
        return Ok((StatusCode::BAD_REQUEST, Json(reply)).into_response());
    }
    let session = sessions.lookup(&headers)?;
    let result = match message {
        Message::Reply(value) => value,
        Message::Notification => return Ok(StatusCode::ACCEPTED.into_response()),
        Message::Cancel(id) => {
            session.cancel(&id);
            return Ok(StatusCode::ACCEPTED.into_response());
        }
        Message::Call { id, tool } => match session.begin(&id, &tool) {
            Some(pending) => pending.run(&state, id, *tool, false).await,
            None => error(id, -32600, "Request is no longer available"),
        },
        Message::Initialize { .. } => unreachable!("initialization handled above"),
    };
    Ok(Json(result).into_response())
}

async fn terminate(
    Extension(sessions): Extension<Arc<Sessions>>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let key = named_session(&headers).ok_or(StatusCode::BAD_REQUEST)?;
    let (session, _) = sessions
        .0
        .lock()
        .expect("sessions lock")
        .remove(key)
        .ok_or(StatusCode::NOT_FOUND)?;
    session.close(Close::Terminate);
    Ok(StatusCode::NO_CONTENT)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/mcp", post(receive).delete(terminate))
        .layer(Extension(Arc::new(Sessions::default())))
}

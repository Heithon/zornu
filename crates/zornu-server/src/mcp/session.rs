use super::protocol::{error, response, tool_result};
use crate::AppState;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, hash_map::Entry},
    sync::{Arc, Mutex},
};
use tokio::sync::oneshot;
use zornu_types::{ConnectorRequest, ToolCall};

#[derive(Clone, Default)]
pub(super) struct Session {
    requests: Arc<Mutex<Requests>>,
}

#[derive(Default)]
struct Requests {
    active: HashMap<String, Cancellation>,
    closed: bool,
}

struct Cancellation {
    sender: Option<oneshot::Sender<()>>,
    needs_client: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Close {
    EndOfInput,
    Terminate,
}

impl Session {
    pub fn begin(&self, id: &Value, tool: &ToolCall) -> Option<Pending> {
        let key = id.to_string();
        let mut requests = self.requests.lock().expect("session lock");
        if requests.closed {
            return None;
        }
        let Entry::Vacant(entry) = requests.active.entry(key.clone()) else {
            return None;
        };
        let (tx, rx) = oneshot::channel();
        entry.insert(Cancellation {
            sender: Some(tx),
            needs_client: matches!(
                tool,
                ToolCall::Connector(ConnectorRequest::Call(_) | ConnectorRequest::CredPrompt(_))
            ),
        });
        Some(Pending {
            session: self.clone(),
            key,
            cancel: rx,
        })
    }

    pub fn cancel(&self, id: &Value) {
        if let Some(tx) = self
            .requests
            .lock()
            .expect("session lock")
            .active
            .get_mut(&id.to_string())
            .and_then(|call| call.sender.take())
        {
            let _ = tx.send(());
        }
    }

    pub fn active(&self) -> bool {
        !self
            .requests
            .lock()
            .expect("session lock")
            .active
            .is_empty()
    }

    pub fn close(&self, mode: Close) {
        let mut requests = self.requests.lock().expect("session lock");
        requests.closed = true;
        // A CLI pipeline can close stdin and keep reading stdout. Finish its accepted
        // data operations, while releasing processes and prompts that need a live client.
        for sender in requests
            .active
            .values_mut()
            .filter(|call| matches!(mode, Close::Terminate) || call.needs_client)
            .filter_map(|call| call.sender.take())
        {
            let _ = sender.send(());
        }
    }
}

pub(super) struct Pending {
    session: Session,
    key: String,
    cancel: oneshot::Receiver<()>,
}

impl Pending {
    pub async fn run(
        mut self,
        state: &AppState,
        id: Value,
        tool: ToolCall,
        forward: bool,
    ) -> Value {
        let result = super::dispatch(state, tool, forward, async {
            let _ = (&mut self.cancel).await;
        })
        .await;
        let body = match result {
            None => return error(id, -32800, "Request cancelled"),
            Some(Ok(value)) => tool_result(&value),
            Some(Err(err)) => json!({
                "isError": true,
                "content": [{"type": "text", "text": err.to_string()}]
            }),
        };
        response(id, "result", body)
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.session
            .requests
            .lock()
            .expect("session lock")
            .active
            .remove(&self.key);
    }
}

#[test]
fn closing_a_session_prevents_a_racing_call_from_starting() {
    let session = Session::default();
    let old_handler = session.clone();
    session.close(Close::Terminate);
    assert!(
        old_handler
            .begin(&json!(1), &ToolCall::Search(Default::default()))
            .is_none()
    );
}

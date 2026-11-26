use super::{
    protocol::{Message, error, initialized, parse},
    session::{Close, Session},
};
use crate::AppState;
use anyhow::Result;
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    task::JoinSet,
};

pub async fn run(state: AppState) -> Result<()> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    let session = Session::default();
    let mut jobs = JoinSet::<Value>::new();
    let mut ready = false;
    let mut eof = false;
    while !eof || !jobs.is_empty() {
        let response = tokio::select! {
            line = lines.next_line(), if !eof => match line? {
                None => {
                    eof = true;
                    session.close(Close::EndOfInput);
                    None
                }
                Some(line) => match parse(line.as_bytes()) {
                    Message::Initialize { id, version } if !ready => {
                        ready = true;
                        Some(initialized(id, version))
                    }
                    Message::Initialize { id, .. } => Some(error(id, -32600, "Already initialized")),
                    Message::Call { id, .. } if !ready => Some(error(id, -32600, "Initialize first")),
                    Message::Call { id, tool } => match session.begin(&id, &tool) {
                        Some(pending) => {
                            let state = state.clone();
                            jobs.spawn(async move { pending.run(&state, id, *tool, true).await });
                            None
                        }
                        None => Some(error(id, -32600, "Request is no longer available")),
                    },
                    Message::Cancel(id) => {
                        session.cancel(&id);
                        None
                    }
                    Message::Reply(reply) => Some(reply),
                    Message::Notification => None,
                }
            },
            joined = jobs.join_next(), if !jobs.is_empty() => joined.transpose()?,
        };
        if let Some(response) = response {
            let mut line = serde_json::to_vec(&response)?;
            line.push(b'\n');
            out.write_all(&line).await?;
            out.flush().await?;
        }
    }
    Ok(())
}

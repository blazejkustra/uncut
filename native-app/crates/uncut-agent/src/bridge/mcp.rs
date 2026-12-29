//! The Model Context Protocol, as far as an agent's program needs it for tools: JSON-RPC with one
//! message on each line.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{Semaphore, mpsc};
use tokio::task::{AbortHandle, JoinSet};
use uncut_compat::json::{parse, stringify};

use crate::js::text_at;
use crate::team::Agents;
use crate::tools::ToolAnswer;

const VERSION: &str = "2025-06-18";
const UNKNOWN_METHOD: i32 = -32601;
const LONGEST_MESSAGE: u64 = 64 << 20;
const MOST_ANSWERS_WAITING: usize = 32;
/// More calls than this wait. A model makes a few at a time.
const MOST_AT_ONCE: usize = 16;

/// Answers one bridge until it goes. What still runs then is dropped.
pub async fn serve(
    mut read: BufReader<OwnedReadHalf>,
    write: OwnedWriteHalf,
    agents: Agents,
    token: String,
) {
    let (answers, waiting) = mpsc::channel(MOST_ANSWERS_WAITING);
    let mut server = Server {
        agents,
        token,
        answers,
        calls: JoinSet::new(),
        running: HashMap::new(),
        places: Arc::new(Semaphore::new(MOST_AT_ONCE)),
    };
    let writing = tokio::spawn(write_all(write, waiting));
    while let Some(line) = next_line(&mut read).await {
        if let Ok(message) = parse(&line) {
            server.on_message(message).await;
        }
    }
    writing.abort();
}

async fn next_line(read: &mut BufReader<OwnedReadHalf>) -> Option<String> {
    let mut line = Vec::new();
    let length = read
        .take(LONGEST_MESSAGE)
        .read_until(b'\n', &mut line)
        .await
        .ok()?;
    let is_whole = length > 0 && (length as u64) < LONGEST_MESSAGE;
    is_whole.then(|| String::from_utf8_lossy(&line).into_owned())
}

async fn write_all(mut write: OwnedWriteHalf, mut answers: mpsc::Receiver<Value>) {
    while let Some(answer) = answers.recv().await {
        let line = stringify(&answer) + "\n";
        if write.write_all(line.as_bytes()).await.is_err() {
            return;
        }
    }
}

struct Server {
    agents: Agents,
    token: String,
    answers: mpsc::Sender<Value>,
    calls: JoinSet<()>,
    /// By the id of the request, as text.
    running: HashMap<String, AbortHandle>,
    places: Arc<Semaphore>,
}

impl Server {
    async fn on_message(&mut self, mut message: Value) {
        let params = message["params"].take();
        let method = text_at(&message, "method");
        let Some(id) = message.get("id").filter(|id| !id.is_null()) else {
            if method == "notifications/cancelled"
                && let Some(call) = self.running.remove(&params["requestId"].to_string())
            {
                call.abort();
            }
            return;
        };
        let result = match method {
            "initialize" => self.hello(&params),
            "ping" => json!({}),
            "tools/list" => {
                let tools = self.agents.tools_of(self.token.clone()).await;
                json!({ "tools": tools.unwrap_or_default() })
            }
            "tools/call" => return self.call(id.clone(), params),
            "" => return,
            method => {
                let error = json!({ "code": UNKNOWN_METHOD, "message": format!("Unknown method {method}") });
                let answer = json!({ "jsonrpc": "2.0", "id": id, "error": error });
                let _ = self.answers.send(answer).await;
                return;
            }
        };
        let _ = self.answers.send(answer_to(id, result)).await;
    }

    fn hello(&self, params: &Value) -> Value {
        json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or(VERSION),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "uncut", "version": self.agents.version() },
        })
    }

    fn call(&mut self, id: Value, mut params: Value) {
        while self.calls.try_join_next().is_some() {}
        self.running.retain(|_, call| !call.is_finished());
        let (agents, token) = (self.agents.clone(), self.token.clone());
        let (answers, places) = (self.answers.clone(), Arc::clone(&self.places));
        let request = id.to_string();
        let call = self.calls.spawn(async move {
            let Ok(_place) = places.acquire().await else {
                return;
            };
            let arguments = match params["arguments"].take() {
                Value::Object(arguments) => arguments,
                _ => Default::default(),
            };
            let name = text_at(&params, "name").to_string();
            let running = tokio::spawn(async move { agents.call(token, &name, arguments).await });
            let abort = AbortOnDrop(running.abort_handle());
            let answer = running.await.unwrap_or_else(|error| {
                tracing::error!("a tool failed: {error}");
                ToolAnswer::refused("Uncut failed at this call. Try it another way.")
            });
            drop(abort);
            let _ = answers.send(answer_to(&id, answer.to_value())).await;
        });
        self.running.insert(request, call);
    }
}

/// A call that nobody waits for any more ends.
struct AbortOnDrop(AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn answer_to(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

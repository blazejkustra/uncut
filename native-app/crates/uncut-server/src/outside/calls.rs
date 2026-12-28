//! The calls of a client. One that takes long is answered in time with its id, and `call_status` has
//! the rest. A call ends when its client cancels it or goes away.

use std::env;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uncut_agent::ClientEdits;
use uncut_agent::tools::may_cost;
use uuid::Uuid;

use super::{Answering, Forward, Working, own, route, tool_answer};

pub(super) const TOOL: &str = "call_status";
/// Codex gives up on a call after 60 seconds.
const PATIENCE: Duration = Duration::from_secs(45);
/// Another wait, in milliseconds.
const PATIENCE_VARIABLE: &str = "UNCUT_CALL_WAIT_MS";
/// Results that nobody has asked for.
const RESULTS_KEPT: usize = 8;
const WRONG_PARAMS: i32 = -32602;
const BROKEN: &str =
    "This call stopped after an error of its own. Read the project before you try again.";
const CLOSING: &str = "Uncut is closing.";

/// Of one client.
pub(super) struct Calls {
    forward: Forward,
    client: String,
    edits: Arc<ClientEdits>,
    patience: Duration,
    kept: Mutex<Vec<Kept>>,
}

/// A call until its client has the result. Dropping it ends its work.
struct Kept {
    id: String,
    /// Those that wait for it or did.
    requests: Vec<Value>,
    tool: String,
    arguments: Value,
    began: Instant,
    result: watch::Receiver<Option<Value>>,
    cancel: CancellationToken,
    _work: Working<()>,
}

pub(super) fn described() -> Value {
    json!({
        "name": TOOL,
        "description": "How a call goes that answered that it still runs. Waits up to 45 seconds for its end, then answers with the result of the call itself, pictures too, or that it goes on: call it again then. A result is given once. Pass cancel to end the call: a recording or an export is thrown away then.",
        "inputSchema": {
            "type": "object",
            "additionalProperties": false,
            "required": ["call"],
            "properties": {
                "call": { "type": "string", "minLength": 1, "description": "The id that the call answered with." },
                "cancel": { "type": "boolean", "description": "Ends the call." },
            },
        },
    })
}

impl Calls {
    pub fn new(forward: Forward) -> Arc<Self> {
        let patience = env::var(PATIENCE_VARIABLE).ok();
        let patience = patience.and_then(|patience| patience.parse().ok());
        Self::with_patience(forward, patience.map_or(PATIENCE, Duration::from_millis))
    }

    fn with_patience(forward: Forward, patience: Duration) -> Arc<Self> {
        Arc::new(Self {
            forward,
            client: Uuid::new_v4().to_string(),
            edits: Arc::default(),
            patience,
            kept: Mutex::default(),
        })
    }

    /// Knows the call when this returns, so that a cancel that comes next finds it.
    pub fn answer(self: &Arc<Self>, message: Value) -> Answering {
        let params = &message["params"];
        match message["method"].as_str() {
            Some("notifications/cancelled") => {
                self.cancel(&params["requestId"]);
                Box::pin(async { None })
            }
            Some("tools/call") if message.get("id").is_some() => {
                let id = message["id"].clone();
                if !params.is_object() {
                    return Box::pin(async move { Some(wrong_params(&id)) });
                }
                let call = match params["name"] == TOOL {
                    true => self.find(&message),
                    false => self.begin(message),
                };
                match call {
                    Ok(call) => self.wait(call, id),
                    Err(why) => Box::pin(async move { Some(tool_answer(&id, &why, true)) }),
                }
            }
            _ => (self.forward)(message),
        }
    }

    /// Ends the work of all of them.
    pub fn end(&self) {
        self.kept().clear();
    }

    fn kept(&self) -> MutexGuard<'_, Vec<Kept>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, mut message: Value) -> Result<String, String> {
        let params = &message["params"];
        let tool = params["name"].as_str().unwrap_or_default().to_string();
        let arguments = params["arguments"].clone();
        let mut kept = self.kept();
        let mut same = kept
            .iter()
            .filter(|call| call.tool == tool && call.arguments == arguments);
        if let Some(same) = same.next()
            && may_cost(&tool)
        {
            return Err(runs_already(&same.id));
        }
        let request = message["id"].clone();
        own::add_to(&mut message, &self.client, &self.edits);
        let (tell, result) = watch::channel(None);
        let cancel = CancellationToken::new();
        let (answering, edits) = ((self.forward)(message), Arc::clone(&self.edits));
        let (is_cancelled, name) = (cancel.clone(), tool.clone());
        let work = tokio::spawn(async move {
            let answer = tokio::select! {
                biased;
                () = is_cancelled.cancelled() => None,
                answer = answering => {
                    Some(answer.unwrap_or_else(|| tool_answer(&Value::Null, CLOSING, true)))
                }
            };
            let mut answer = answer.unwrap_or_else(|| cancelled(&name));
            own::take_from(&mut answer, &edits);
            tell.send_replace(Some(answer));
        });
        let id = Uuid::new_v4().simple().to_string()[..8].to_string();
        kept.push(Kept {
            id: id.clone(),
            requests: vec![request],
            tool,
            arguments,
            began: Instant::now(),
            result,
            cancel,
            _work: Working(work),
        });
        let mut results = kept.iter().filter(|call| !call.is_running());
        if results.clone().count() > RESULTS_KEPT
            && let Some(oldest) = results.next().map(|call| call.id.clone())
        {
            kept.retain(|call| call.id != oldest);
        }
        Ok(id)
    }

    /// The call that `call_status` is about.
    fn find(&self, message: &Value) -> Result<String, String> {
        let arguments = &message["params"]["arguments"];
        let id = arguments["call"].as_str().unwrap_or_default();
        let mut kept = self.kept();
        let call = kept.iter_mut().find(|call| call.id == id);
        let call = call.ok_or_else(|| not_known(id))?;
        call.requests.push(message["id"].clone());
        if arguments["cancel"] == true {
            call.cancel.cancel();
        }
        Ok(id.to_string())
    }

    /// Clients without a session share one of these, and may count their requests alike. Then
    /// nothing is ended.
    fn cancel(&self, request: &Value) {
        let mut kept = self.kept();
        let is_meant = |call: &Kept| call.is_running() && call.requests.contains(request);
        if kept.iter().filter(|call| is_meant(call)).count() == 1 {
            kept.retain(|call| !is_meant(call));
        }
    }

    /// The request has its answer, so its id can come again.
    fn note_answered(&self, id: &str, request: &Value) {
        let mut kept = self.kept();
        if let Some(call) = kept.iter_mut().find(|call| call.id == id) {
            call.requests.retain(|known| known != request);
        }
    }

    fn forget(&self, id: &str) -> bool {
        let mut kept = self.kept();
        let before = kept.len();
        kept.retain(|call| call.id != id);
        kept.len() != before
    }

    fn wait(self: &Arc<Self>, id: String, request: Value) -> Answering {
        let result = self
            .kept()
            .iter()
            .find(|call| call.id == id)
            .map(|call| call.result.clone());
        let mut client = WhileWaiting {
            calls: Arc::clone(self),
            id,
            is_over: false,
        };
        Box::pin(async move {
            let mut result = result?;
            let ended = timeout(client.calls.patience, result.wait_for(Option::is_some)).await;
            let ended = ended.map(|ended| ended.ok().and_then(|answer| answer.clone()));
            client.is_over = ended.is_ok();
            let mut answer = match ended {
                Ok(Some(answer)) => {
                    client.calls.forget(&client.id);
                    answer
                }
                Ok(None) if client.calls.forget(&client.id) => {
                    tool_answer(&Value::Null, BROKEN, true)
                }
                Ok(None) => return None,
                Err(_) => {
                    let still_running = client.calls.still_running(&client.id).await;
                    client.is_over = true;
                    client.calls.note_answered(&client.id, &request);
                    still_running?
                }
            };
            answer["id"] = request;
            Some(answer)
        })
    }

    async fn still_running(&self, id: &str) -> Option<Value> {
        let (tool, began) = {
            let kept = self.kept();
            let call = kept.iter().find(|call| call.id == id)?;
            (call.tool.clone(), call.began)
        };
        let mut said = json!({
            "running": tool,
            "call": id,
            "seconds": began.elapsed().as_secs(),
        });
        if tool == "export_video" {
            let asked = (self.forward)(route::ask_how_far());
            if let Some(progress) = asked.await.as_ref().and_then(route::how_far) {
                said["progress"] = progress.into();
            }
        }
        said["note"] = format!("It goes on. Call {TOOL} with this call until it answers with the result. Don't make the same call again. {TOOL} with cancel ends it.").into();
        Some(tool_answer(&Value::Null, &said.to_string(), false))
    }
}

impl Kept {
    fn is_running(&self) -> bool {
        self.result.borrow().is_none()
    }
}

/// A client that goes away before it is answered takes the call along.
struct WhileWaiting {
    calls: Arc<Calls>,
    id: String,
    is_over: bool,
}

impl Drop for WhileWaiting {
    fn drop(&mut self) {
        if !self.is_over {
            self.calls.forget(&self.id);
        }
    }
}

fn wrong_params(id: &Value) -> Value {
    let error = json!({
        "code": WRONG_PARAMS,
        "message": "params has to be an object with the name of a tool and its arguments.",
    });
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
}

fn runs_already(id: &str) -> String {
    format!(
        "Not done: the same call was made before and its result is still to come, so it could cost the user money twice. Get the result with {TOOL} and {{\"call\": \"{id}\"}}."
    )
}

fn not_known(id: &str) -> String {
    format!(
        "There is no call \"{id}\" whose result is still to come. Pass the id that the call answered with as call. A result is given once, and calls end with this server."
    )
}

fn cancelled(tool: &str) -> Value {
    let cost = match may_cost(tool) {
        true => " What another service had begun may cost money all the same.",
        false => "",
    };
    let said = json!({
        "cancelled": tool,
        "note": format!("The call was ended before it was done. Read the project before you go on.{cost}"),
    });
    tool_answer(&Value::Null, &said.to_string(), false)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::Notify;

    use super::*;

    /// What answers the calls: at once, or when it is let go on.
    #[derive(Default)]
    struct Service {
        goes_on: Notify,
        at_work: Arc<AtomicUsize>,
    }

    struct AtWork(Arc<AtomicUsize>);

    impl Drop for AtWork {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl Service {
        fn calls(self: &Arc<Self>) -> Arc<Calls> {
            let service = Arc::clone(self);
            let forward: Forward = Arc::new(move |message| {
                let service = Arc::clone(&service);
                Box::pin(async move { Some(service.answer(&message).await) })
            });
            Calls::with_patience(forward, Duration::from_millis(50))
        }

        async fn answer(&self, message: &Value) -> Value {
            if message["params"]["name"] != "project_read" {
                self.at_work.fetch_add(1, Ordering::SeqCst);
                let _at_work = AtWork(Arc::clone(&self.at_work));
                self.goes_on.notified().await;
            }
            let picture = json!({ "type": "image", "data": "AAAA", "mimeType": "image/png" });
            let result = json!({ "content": [picture] });
            json!({ "jsonrpc": "2.0", "id": message["id"], "result": result })
        }

        async fn is_idle(&self) {
            while self.at_work.load(Ordering::SeqCst) > 0 {
                tokio::task::yield_now().await;
            }
        }
    }

    fn call(id: u64, tool: &str, arguments: Value) -> Value {
        let params = json!({ "name": tool, "arguments": arguments });
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params })
    }

    fn text_of(answer: &Value) -> &str {
        answer["result"]["content"][0]["text"].as_str().unwrap()
    }

    fn call_in(answer: &Value) -> Value {
        let said: Value = serde_json::from_str(text_of(answer)).unwrap();
        said["call"].clone()
    }

    #[tokio::test]
    async fn a_long_call_gives_its_result_later_and_is_not_paid_twice() {
        let service = Arc::new(Service::default());
        let calls = service.calls();
        let lake = json!({ "prompt": "a lake" });
        let begun = calls.answer(call(1, "generate_media", lake.clone())).await;
        let which = json!({ "call": call_in(&begun.unwrap()) });

        let again = calls.answer(call(2, "generate_media", lake.clone())).await;
        let again = again.unwrap();
        assert_eq!(again["result"]["isError"], true);
        let id = which["call"].as_str().unwrap();
        assert!(text_of(&again).contains(id), "{again}");
        let read = calls.answer(call(3, "project_read", json!({}))).await;
        assert_eq!(read.unwrap()["id"], 3);

        service.goes_on.notify_one();
        let result = calls.answer(call(4, TOOL, which)).await.unwrap();
        assert_eq!(result["id"], 4);
        assert_eq!(result["result"]["content"][0]["type"], "image", "{result}");
        for tool in ["generate_media", "of_a_plugin", "of_a_plugin"] {
            let anew = calls.answer(call(5, tool, lake.clone())).await.unwrap();
            assert!(call_in(&anew).is_string());
        }
    }

    #[tokio::test]
    async fn a_cancelled_call_ends_its_work_and_is_not_answered() {
        let service = Arc::new(Service::default());
        let calls = service.calls();
        let cancel = |id: u64| {
            let params = json!({ "requestId": id });
            json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": params })
        };
        let answering = calls.answer(call(1, "screen_record", json!({})));
        assert_eq!(calls.answer(cancel(1)).await, None);
        assert_eq!(answering.await, None);

        let begun = calls.answer(call(2, "screen_record", json!({}))).await;
        let which = json!({ "call": call_in(&begun.unwrap()) });
        assert_eq!(service.at_work.load(Ordering::SeqCst), 1);
        let of_another = calls.answer(call(2, "ask_user", json!({})));
        calls.answer(cancel(2)).await;
        assert_eq!(of_another.await, None);
        let waiting = calls.answer(call(3, TOOL, which));
        assert_eq!(calls.kept().len(), 1);
        calls.answer(cancel(3)).await;
        assert_eq!(waiting.await, None);
        service.is_idle().await;

        drop(calls.answer(call(4, "screen_record", json!({}))));
        assert!(calls.kept().is_empty());
        let wrong = json!({ "id": 5, "method": "tools/call", "params": ["screen_record"] });
        let refused = calls.answer(wrong).await.unwrap();
        assert_eq!(
            (&refused["id"], &refused["error"]["code"]),
            (&json!(5), &json!(WRONG_PARAMS))
        );
    }
}

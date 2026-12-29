//! Sends events in small groups, as OpenTelemetry's logs. A group that doesn't arrive is forgotten.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use reqwest::Client;
use serde_json::{Value, json};
use uncut_core::release::VERSION;
use url::Url;

use super::events::Event;

const ENDPOINT: &str = "https://uncut-telemetry.blazejkustra.workers.dev/v1/logs";
const GROUP: usize = 20;
const GROUP_WAITS: Duration = Duration::from_secs(10);
const MOST_WAITING: usize = 200;
const TIME_TO_SEND: Duration = Duration::from_millis(1500);
const TIME_TO_FINISH: Duration = Duration::from_secs(2);

/// Where events go.
#[derive(Clone, Debug)]
pub struct Destination {
    pub address: String,
    pub token: String,
}

impl Destination {
    /// A release has a token in it. For rehearsals the environment may name a server on this computer.
    pub fn of_this_build() -> Option<Self> {
        let set = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
        if let Some(address) = set("UNCUT_TELEMETRY_ENDPOINT") {
            let token = set("UNCUT_TELEMETRY_TOKEN")?;
            return is_here(&address).then_some(Self { address, token });
        }
        let token = option_env!("UNCUT_TELEMETRY_TOKEN").filter(|token| !token.is_empty())?;
        Some(Self {
            address: ENDPOINT.to_string(),
            token: token.to_string(),
        })
    }
}

fn is_here(address: &str) -> bool {
    let url = Url::parse(address).ok();
    let host = url.as_ref().and_then(Url::host_str);
    host.is_some_and(|host| ["127.0.0.1", "localhost", "[::1]"].contains(&host))
}

/// The thread that sends, and whether it is over.
pub(super) struct Line(Arc<(Mutex<bool>, Condvar)>);

pub(super) fn start(destination: Destination) -> Option<(Line, Sender<Event>)> {
    let (send, waiting) = bounded(MOST_WAITING);
    let is_over = Arc::new((Mutex::new(false), Condvar::new()));
    let told = Arc::clone(&is_over);
    let work = move || {
        if let Some(post) = Post::new(destination) {
            run(&waiting, &post);
        }
        *told.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
        told.1.notify_all();
    };
    let thread = std::thread::Builder::new().name("uncut-telemetry".to_string());
    thread.spawn(work).ok()?;
    Some((Line(is_over), send))
}

impl Line {
    /// After the queue is closed.
    pub fn finish(&self) {
        let (is_over, news) = &*self.0;
        let is_over = is_over.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = news.wait_timeout_while(is_over, TIME_TO_FINISH, |is_over| !*is_over);
    }
}

fn run(waiting: &Receiver<Event>, post: &Post) {
    while let Ok(first) = waiting.recv() {
        let mut group = vec![record(&first)];
        let until = Instant::now() + GROUP_WAITS;
        while group.len() < GROUP {
            match waiting.recv_deadline(until) {
                Ok(event) => group.push(record(&event)),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
        post.send(&group);
    }
}

struct Post {
    destination: Destination,
    client: Client,
    runtime: tokio::runtime::Runtime,
}

impl Post {
    fn new(destination: Destination) -> Option<Self> {
        let mut runtime = tokio::runtime::Builder::new_current_thread();
        Some(Self {
            destination,
            client: Client::builder().timeout(TIME_TO_SEND).build().ok()?,
            runtime: runtime.enable_all().build().ok()?,
        })
    }

    fn send(&self, records: &[Value]) {
        let about = [("service.name", "uncut"), ("service.version", VERSION)];
        let about = about.map(|(name, value)| attribute(name, &json!(value)));
        let body = json!({ "resourceLogs": [{
            "resource": { "attributes": about },
            "scopeLogs": [{ "scope": { "name": "uncut" }, "logRecords": records }],
        }] });
        let post = self.client.post(&self.destination.address);
        let post = post
            .bearer_auth(&self.destination.token)
            .header("content-type", "application/json")
            .body(body.to_string());
        let _ = self.runtime.block_on(async { post.send().await });
    }
}

fn attribute(name: &str, value: &Value) -> Value {
    let value = match value {
        Value::Bool(it) => json!({ "boolValue": it }),
        Value::Number(it) => json!({ "intValue": it.to_string() }),
        Value::String(it) => json!({ "stringValue": it }),
        _ => json!({}),
    };
    json!({ "key": name, "value": value })
}

fn record(event: &Event) -> Value {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = since.unwrap_or_default().as_nanos().to_string();
    let system = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let processor = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let base = [
        ("event.name", json!(event.name)),
        ("app_version", json!(VERSION)),
        ("os", json!(system)),
        ("arch", json!(processor)),
        ("runtime", json!("native")),
    ];
    let known = event.facts.iter().filter(|(_, value)| !value.is_null());
    let facts = base.iter().chain(known);
    json!({
        "timeUnixNano": now,
        "observedTimeUnixNano": now,
        "severityNumber": 9,
        "severityText": "INFO",
        "body": { "stringValue": event.name },
        "attributes": facts.map(|(name, value)| attribute(name, value)).collect::<Vec<_>>(),
    })
}

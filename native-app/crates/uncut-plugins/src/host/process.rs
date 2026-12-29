//! One plugin's program: an MCP server on its standard input and output, one JSON message a line.

use std::collections::HashMap;
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, Command};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uncut_compat::json;
use uncut_compat::text::first_units;
use uncut_compat::trouble;

use super::command::{Surroundings, resolve};
use super::guard::Guard;
use super::{Progress, Requests};
use crate::group::{Group, GroupId};

/// Longer lines stop the plugin. Pictures in an answer make long ones.
pub const LONGEST_LINE: usize = 16 * 1024 * 1024;
const LONGEST_START: Duration = Duration::from_secs(20);
/// Between asking a program to end and killing it.
const LAST_WORDS: Duration = Duration::from_millis(500);
/// For what an ended program wrote last.
const LAST_ANSWERS: Duration = Duration::from_millis(200);
/// How many requests of one plugin are worked on at once.
const MOST_REQUESTS: usize = 8;
const ERRORS_KEPT: usize = 4000;
const LONGEST_PROGRESS: usize = 200;

/// How a plugin's program is started.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub id: String,
    pub name: String,
    pub folder: PathBuf,
    pub command: String,
    pub arguments: Vec<String>,
    /// For one call.
    pub timeout: Duration,
}

impl Spec {
    pub fn starts_the_same(&self, other: &Self) -> bool {
        (&self.folder, &self.command, &self.arguments)
            == (&other.folder, &other.command, &other.arguments)
    }
}

/// Why a request has no answer, in one sentence without its full stop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    TimedOut(String),
    Cancelled,
    Said(String),
}

pub(crate) const CANCELLED: &str = "The call was cancelled: the agent turn ended.";

pub(crate) struct Process {
    shared: Arc<Shared>,
}

struct Shared {
    name: String,
    id: String,
    group: GroupId,
    /// None once its input is closed.
    lines: Mutex<Option<mpsc::UnboundedSender<String>>>,
    state: Mutex<State>,
    has_ended: watch::Sender<bool>,
    requests: Option<Requests>,
    serving: AtomicUsize,
}

#[derive(Default)]
struct State {
    waiting: HashMap<u64, Waiting>,
    last_id: u64,
    /// The end of what it wrote to standard error.
    errors: Vec<u8>,
    is_gone: bool,
    is_stopped_by_us: bool,
}

struct Waiting {
    answer: oneshot::Sender<Result<Value, Failure>>,
    progress: Option<Progress>,
}

impl Process {
    /// Starts it and shakes hands.
    pub async fn start(
        spec: &Spec,
        around: &Surroundings,
        requests: Option<Requests>,
    ) -> Result<Self, String> {
        let couldnt = |reason: String| format!("Couldn't start {}: {reason}.", spec.name);
        let process = Self::spawn(spec, around, requests).await.map_err(couldnt)?;
        let hello = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "uncut", "version": env!("CARGO_PKG_VERSION") }
        });
        let answer = process.request("initialize", hello, LONGEST_START, None, None);
        if let Err(failure) = answer.await {
            process.kill();
            return Err(couldnt(match failure {
                Failure::TimedOut(_) => {
                    format!("it didn't answer within {} s", LONGEST_START.as_secs())
                }
                Failure::Cancelled => "it was stopped".to_string(),
                Failure::Said(reason) => reason,
            }));
        }
        process
            .shared
            .write(json!({ "method": "notifications/initialized" }));
        Ok(process)
    }

    async fn spawn(
        spec: &Spec,
        around: &Surroundings,
        requests: Option<Requests>,
    ) -> Result<Self, String> {
        let program = resolve(&spec.command, &spec.folder, around).await?;
        let mut command = Command::new(&program.file);
        command
            .args(&program.flags)
            .args(&spec.arguments)
            .current_dir(&spec.folder)
            .env_clear()
            .envs(around.variables.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut group = Group::start(&mut command).map_err(|error| trouble::reason(&error))?;
        let guard = Guard::over(group.id()).map_err(|error| trouble::reason(&error))?;
        let child = group.child();
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err("it has no input and output".to_string());
        };
        let (lines, to_write) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            name: spec.name.clone(),
            id: spec.id.clone(),
            group: group.id(),
            lines: Mutex::new(Some(lines)),
            state: Mutex::default(),
            has_ended: watch::Sender::new(false),
            requests,
            serving: AtomicUsize::new(0),
        });
        tokio::spawn(write(to_write, input));
        let reading = tokio::spawn(read(Arc::clone(&shared), output));
        let reading_errors = tokio::spawn(read_errors(Arc::clone(&shared), errors));
        let waiting = Arc::clone(&shared);
        tokio::spawn(async move {
            let status = group.child().wait().await;
            drop(guard);
            drop(group);
            let all = async { tokio::join!(reading, reading_errors) };
            let _ = timeout(LAST_ANSWERS, all).await;
            waiting.end(&status);
        });
        Ok(Self { shared })
    }

    pub fn is_alive(&self) -> bool {
        !self.shared.state().is_gone
    }

    pub fn number(&self) -> i32 {
        self.shared.group.number()
    }

    pub fn was_stopped_by_us(&self) -> bool {
        self.shared.state().is_stopped_by_us
    }

    pub async fn request(
        &self,
        method: &str,
        parameters: Value,
        longest: Duration,
        cancel: Option<&CancellationToken>,
        progress: Option<Progress>,
    ) -> Result<Value, Failure> {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err(Failure::Cancelled);
        }
        let (id, answer) = self.shared.expect(progress.clone())?;
        let mut parameters = parameters;
        if progress.is_some() {
            parameters["_meta"]["progressToken"] = id.into();
        }
        self.shared
            .write(json!({ "id": id, "method": method, "params": parameters }));
        let _forget = Forget(&self.shared, id);
        let cancelled = async {
            match cancel {
                Some(cancel) => cancel.cancelled().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            answer = answer => answer.unwrap_or_else(|_| Err(self.shared.not_running())),
            () = cancelled => {
                self.shared.write(json!({
                    "method": "notifications/cancelled",
                    "params": { "requestId": id, "reason": "The agent turn ended." }
                }));
                Err(Failure::Cancelled)
            }
            () = tokio::time::sleep(longest) => Err(Failure::TimedOut(format!(
                "{} didn't answer within {} s",
                self.shared.name,
                (longest.as_secs_f64() * 10.0).round() / 10.0
            ))),
        }
    }

    pub fn kill(&self) {
        self.shared.state().is_stopped_by_us = true;
        self.shared.kill();
    }

    /// Closes its input, asks it to end, and kills it when it doesn't.
    pub async fn stop(&self) {
        self.shared.state().is_stopped_by_us = true;
        self.shared.close_input();
        if !self.is_alive() {
            return;
        }
        self.shared.group.ask_to_end();
        if timeout(LAST_WORDS, self.ended()).await.is_err() {
            self.shared.kill();
            self.ended().await;
        }
    }

    pub async fn ended(&self) {
        let mut has_ended = self.shared.has_ended.subscribe();
        let _ = has_ended.wait_for(|has_ended| *has_ended).await;
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.shared.kill();
    }
}

struct Forget<'a>(&'a Shared, u64);

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        self.0.state().waiting.remove(&self.1);
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The number of a group that has ended may belong to another program.
    fn kill(&self) {
        if !self.state().is_gone {
            self.group.kill();
        }
    }

    fn close_input(&self) {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        *lines = None;
    }

    fn write(&self, mut message: Value) {
        message["jsonrpc"] = "2.0".into();
        let lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(lines) = lines.as_ref() {
            let _ = lines.send(format!("{}\n", json::stringify(&message)));
        }
    }

    fn not_running(&self) -> Failure {
        Failure::Said(format!("{} isn't running", self.name))
    }

    fn expect(
        &self,
        progress: Option<Progress>,
    ) -> Result<(u64, oneshot::Receiver<Result<Value, Failure>>), Failure> {
        let mut state = self.state();
        if state.is_gone {
            drop(state);
            return Err(self.not_running());
        }
        state.last_id += 1;
        let id = state.last_id;
        let (answer, waiting) = oneshot::channel();
        state.waiting.insert(id, Waiting { answer, progress });
        Ok((id, waiting))
    }

    fn end(&self, status: &io::Result<ExitStatus>) {
        self.close_input();
        let mut state = self.state();
        state.is_gone = true;
        let reason = if state.is_stopped_by_us {
            format!("{} was stopped", self.name)
        } else {
            let how = describe_end(status);
            format!("{} stopped ({how}){}", self.name, last_error(&state.errors))
        };
        for (_, waiting) in state.waiting.drain() {
            let _ = waiting.answer.send(Err(Failure::Said(reason.clone())));
        }
        drop(state);
        self.has_ended.send_replace(true);
    }

    /// Whatever a plugin sends, nothing of ours breaks: a line that makes no sense is passed over.
    fn hear(self: &Arc<Self>, line: &[u8]) {
        let Ok(Value::Object(message)) = json::parse(&String::from_utf8_lossy(line)) else {
            return;
        };
        let id = message.get("id").filter(|id| !id.is_null());
        let method = message.get("method").and_then(Value::as_str);
        let parameters = || message.get("params").cloned().unwrap_or_default();
        match (method, id) {
            (Some("notifications/progress"), None) => self.hear_progress(&parameters()),
            (Some(method), Some(id)) if id.is_number() || id.is_string() => {
                self.serve(id.clone(), method, parameters());
            }
            (Some(_), _) => {}
            (None, Some(id)) => {
                if let Some(waiting) = id.as_u64().and_then(|id| self.state().waiting.remove(&id)) {
                    let answer = message.get("result").cloned().unwrap_or_default();
                    let error = message.get("error").filter(|error| !error.is_null());
                    let _ = waiting.answer.send(match error {
                        Some(error) => Err(self.said_error(error)),
                        None => Ok(answer),
                    });
                }
            }
            (None, None) => {}
        }
    }

    fn said_error(&self, error: &Value) -> Failure {
        let message = error.get("message").and_then(Value::as_str);
        let message = message.map_or_else(|| json::stringify(error), str::to_string);
        Failure::Said(format!(
            "{} answered with an error: {}",
            self.name,
            first_units(&message, 2000)
        ))
    }

    fn hear_progress(&self, told: &Value) {
        let id = told.get("progressToken").and_then(Value::as_u64);
        let state = self.state();
        let waiting = id.and_then(|id| state.waiting.get(&id));
        let progress = waiting.and_then(|waiting| waiting.progress.clone());
        drop(state);
        let done = told.get("progress").and_then(Value::as_f64);
        if let (Some(progress), Some(done)) = (progress, done) {
            let total = told.get("total").and_then(Value::as_f64);
            let message = told.get("message").and_then(Value::as_str);
            let message = message.map(str::trim).filter(|text| !text.is_empty());
            progress(super::Step {
                done,
                total: total.filter(|total| *total > 0.0),
                message: message.map(|text| first_units(text, LONGEST_PROGRESS)),
            });
        }
    }

    /// A plugin asks something of Uncut.
    fn serve(self: &Arc<Self>, id: Value, method: &str, parameters: Value) {
        let refuse = |code: i64, message: String| {
            self.write(json!({ "id": id, "error": { "code": code, "message": message } }));
        };
        if method == "ping" {
            self.write(json!({ "id": id, "result": {} }));
            return;
        }
        let answer = self.requests.as_ref();
        let answer = answer.filter(|_| method.starts_with("uncut/"));
        let Some(answer) = answer.and_then(|ask| ask(&self.id, method, parameters)) else {
            let message = format!("Uncut doesn't offer {}", first_units(method, 100));
            return refuse(-32601, message);
        };
        if self.serving.fetch_add(1, Ordering::AcqRel) >= MOST_REQUESTS {
            self.serving.fetch_sub(1, Ordering::AcqRel);
            let message =
                format!("Uncut works on at most {MOST_REQUESTS} requests from a plugin at once.");
            return refuse(-32000, message);
        }
        let shared = Arc::clone(self);
        tokio::spawn(async move {
            let answer = tokio::select! {
                answer = answer => answer,
                () = ended(&shared) => return,
            };
            shared.serving.fetch_sub(1, Ordering::AcqRel);
            shared.write(match answer {
                Ok(result) => json!({ "id": id, "result": result }),
                Err(problem) => {
                    let message = first_units(&problem, 2000);
                    json!({ "id": id, "error": { "code": -32000, "message": message } })
                }
            });
        });
    }
}

async fn ended(shared: &Shared) {
    let mut has_ended = shared.has_ended.subscribe();
    let _ = has_ended.wait_for(|has_ended| *has_ended).await;
}

/// Ends when nobody can write any more, which closes the program's input.
async fn write(mut lines: mpsc::UnboundedReceiver<String>, mut input: ChildStdin) {
    while let Some(line) = lines.recv().await {
        if input.write_all(line.as_bytes()).await.is_err() {
            return;
        }
    }
}

async fn read(shared: Arc<Shared>, mut output: impl AsyncRead + Unpin) {
    let mut chunk = vec![0; 64 * 1024];
    let mut line = Vec::new();
    loop {
        let length = match output.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(length) => length,
        };
        let mut rest = &chunk[..length];
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            line.extend_from_slice(&rest[..end]);
            shared.hear(&line);
            line = Vec::new();
            rest = &rest[end + 1..];
        }
        line.extend_from_slice(rest);
        if line.len() > LONGEST_LINE {
            let most = LONGEST_LINE / 1024 / 1024;
            let problem = format!("\nit sent more than {most} MB in one message");
            shared.state().errors.extend(problem.into_bytes());
            shared.kill();
            return;
        }
    }
}

async fn read_errors(shared: Arc<Shared>, mut errors: impl AsyncRead + Unpin) {
    let mut chunk = [0; 4096];
    while let Ok(length @ 1..) = errors.read(&mut chunk).await {
        let mut state = shared.state();
        let kept = &mut state.errors;
        kept.extend_from_slice(&chunk[..length]);
        let too_many = kept.len().saturating_sub(ERRORS_KEPT);
        kept.drain(..too_many);
    }
}

fn describe_end(status: &io::Result<ExitStatus>) -> String {
    let Ok(status) = status else {
        return "exit code null".to_string();
    };
    match (status.signal(), status.code()) {
        (Some(signal), _) => signal_name(signal),
        (None, Some(code)) => format!("exit code {code}"),
        (None, None) => "exit code null".to_string(),
    }
}

fn signal_name(number: i32) -> String {
    use rustix::process::Signal;
    let known = [
        (Signal::HUP, "SIGHUP"),
        (Signal::INT, "SIGINT"),
        (Signal::QUIT, "SIGQUIT"),
        (Signal::ILL, "SIGILL"),
        (Signal::TRAP, "SIGTRAP"),
        (Signal::ABORT, "SIGABRT"),
        (Signal::BUS, "SIGBUS"),
        (Signal::FPE, "SIGFPE"),
        (Signal::KILL, "SIGKILL"),
        (Signal::SEGV, "SIGSEGV"),
        (Signal::PIPE, "SIGPIPE"),
        (Signal::TERM, "SIGTERM"),
    ];
    let mut known = known.iter();
    let name = known.find(|(signal, _)| signal.as_raw() == number);
    name.map_or_else(
        || format!("signal {number}"),
        |(_, name)| (*name).to_string(),
    )
}

fn last_error(errors: &[u8]) -> String {
    let errors = String::from_utf8_lossy(errors);
    let line = errors.trim().lines().last().map(str::trim);
    let line = line.filter(|line| !line.is_empty());
    line.map(|line| format!(": {}", first_units(line, 300)))
        .unwrap_or_default()
}

//! The critic's own Claude: started for one message, without tools, settings or a chat to go back to.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, SystemTime};

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStderr, ChildStdout, Command};
use uncut_protocol::agent::CriticUsage;

use crate::environment::{Environment, give};
use crate::js::head;
use crate::limits::{Limits, SignIn, has_failed, why_claude_failed};
use crate::process::Group;
use crate::session::folder;

const RULES: &str = include_str!("../../assets/critic.txt");
const LONGEST: Duration = Duration::from_secs(4 * 60);
const LONGEST_COMPLAINT: u64 = 64 * 1024;

pub struct Program<'a> {
    pub path: PathBuf,
    pub environment: &'a Environment,
    pub model: Option<String>,
}

/// Its answer and what it cost. Dropping it ends the program.
pub async fn run(program: Program<'_>, message: &Value) -> Result<(String, CriticUsage), String> {
    let set = program.environment.own().text("UNCUT_CRITIC_MS");
    let set = set
        .and_then(|text| text.parse().ok())
        .map(Duration::from_millis);
    let longest = set.unwrap_or(LONGEST);
    let answer = tokio::time::timeout(longest, ask(program, message)).await;
    let late = || Err(format!("it didn't answer in {} s", longest.as_secs()));
    answer.unwrap_or_else(|_| late())
}

async fn ask(program: Program<'_>, message: &Value) -> Result<(String, CriticUsage), String> {
    let failed = |error: std::io::Error| format!("Claude Code couldn't start: {error}");
    let environment = program.environment;
    environment.ready().await;
    let folder = folder::make().map_err(failed)?;
    let mut command = Command::new(&program.path);
    give(&mut command, &environment.of_claude());
    command
        .args(["-p", "--input-format", "stream-json"])
        .args(["--output-format", "stream-json", "--verbose"])
        .args(["--tools", "", "--strict-mcp-config"])
        .args(["--setting-sources", "", "--permission-mode", "dontAsk"])
        .args(["--no-session-persistence", "--system-prompt", RULES.trim()]);
    let sign_in = environment.sign_in_settings();
    if !sign_in.is_empty() {
        let file = folder.path().join("claude-settings.json");
        let settings = sign_in.with(&Value::Object(Default::default()));
        folder::write_private(&file, &settings.to_string()).map_err(failed)?;
        command.arg("--settings").arg(file);
    }
    if let Some(model) = &program.model {
        command.args(["--model", model]);
    }
    command
        .current_dir(folder.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut group = Group::start(&mut command).map_err(failed)?;
    let child = group.child();
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let tell = async {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(format!("{message}\n").as_bytes()).await;
        }
    };
    let ((), result, complaint) = tokio::join!(tell, result_of(stdout), all_of(stderr));
    let Some(result) = result else {
        let last = complaint
            .trim()
            .lines()
            .last()
            .unwrap_or("it ended without an answer");
        return Err(head(last, 300));
    };
    let answer = result["result"].as_str();
    match answer.filter(|_| !has_failed(&result)) {
        Some(answer) => Ok((answer.to_string(), usage(&result))),
        None => Err(why(environment, &result)),
    }
}

/// The line with its answer. What it still says after it doesn't matter.
async fn result_of(stdout: Option<ChildStdout>) -> Option<Value> {
    let mut lines = BufReader::new(stdout?).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let said: Option<Value> = serde_json::from_str(&line).ok();
        if let Some(said) = said.filter(|said| said["type"] == "result") {
            return Some(said);
        }
    }
    None
}

async fn all_of(stderr: Option<ChildStderr>) -> String {
    let mut said = Vec::new();
    if let Some(stderr) = stderr {
        let _ = stderr.take(LONGEST_COMPLAINT).read_to_end(&mut said).await;
    }
    String::from_utf8_lossy(&said).into_owned()
}

fn why(environment: &Environment, result: &Value) -> String {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.unwrap_or_default().as_millis() as f64;
    let folder = environment.own().text("CLAUDE_CONFIG_DIR");
    let sign_in = SignIn {
        source: None,
        key_place: environment.key_place(),
    };
    let folder = folder.map(std::path::Path::new);
    let known = why_claude_failed(result, &Limits::default(), now, folder, sign_in);
    let said = || head(result["result"].as_str().unwrap_or("no answer"), 300);
    known.unwrap_or_else(said)
}

fn usage(result: &Value) -> CriticUsage {
    let tokens = |key: &str| result["usage"][key].as_f64().unwrap_or_default();
    let models = result["modelUsage"].as_object();
    CriticUsage {
        cost_usd: result["total_cost_usd"].as_f64(),
        input_tokens: tokens("input_tokens"),
        cache_read_tokens: tokens("cache_read_input_tokens"),
        cache_write_tokens: tokens("cache_creation_input_tokens"),
        output_tokens: tokens("output_tokens"),
        ms: result["duration_ms"].as_f64(),
        model: models.and_then(|models| models.keys().next().cloned()),
    }
}

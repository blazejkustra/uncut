//! Drawings by the user's own Claude Code, asked once and without tools.

use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;
use uncut_agent::environment::{Environment, give};
use uncut_compat::text::first_units;
use uncut_plugins::generators::Draws;
use uncut_plugins::{Group, Guard};

use crate::plugins::Programs;

const LONGEST: Duration = Duration::from_secs(4 * 60);
const MOST_SAID: u64 = 4 * 1024 * 1024;
const LONGEST_REASON: usize = 300;
const NOT_INSTALLED: &str = "Claude Code isn't installed: the SVG generator writes its pictures \
                             with your Claude Code (Settings shows how to install it).";

pub(super) struct Claude {
    programs: Arc<Programs>,
}

impl Claude {
    pub fn new(programs: Arc<Programs>) -> Self {
        Self { programs }
    }
}

impl Draws for Claude {
    fn draw(
        &self,
        question: String,
        rules: &'static str,
        cancel: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>> {
        let programs = Arc::clone(&self.programs);
        Box::pin(async move {
            tokio::select! {
                () = cancel.cancelled() => Err("Cancelled.".into()),
                answer = tokio::time::timeout(LONGEST, ask(&programs, &question, rules)) => {
                    let too_late = || Err("Claude didn't answer in 4 minutes.".into());
                    answer.unwrap_or_else(|_| too_late())
                }
            }
        })
    }
}

async fn ask(programs: &Programs, question: &str, rules: &str) -> Result<String, String> {
    let environment = programs.environment().await;
    let program = program(environment).ok_or(NOT_INSTALLED)?;
    let folder = tempfile::Builder::new().prefix("uncut-svg-").tempdir();
    let folder = folder.map_err(couldnt_start)?;
    let mut command = Command::new(program);
    give(&mut command, &environment.of_claude());
    command
        .args(["-p", "--output-format", "json", "--tools", ""])
        .args(["--strict-mcp-config", "--permission-mode", "dontAsk"])
        .args(["--append-system-prompt", rules])
        .current_dir(folder.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut group = Group::start(&mut command).map_err(couldnt_start)?;
    let _guard = Guard::over(group.id()).map_err(couldnt_start)?;
    let child = group.child();
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let tell = async {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(question.as_bytes()).await;
        }
    };
    let ((), said, complaint) = tokio::join!(tell, all_of(stdout), all_of(stderr));
    let status = child.wait().await.map_err(couldnt_start)?;
    if !status.success() {
        let code = status.code().map_or("null".into(), |code| code.to_string());
        let last = complaint.trim().lines().last().unwrap_or_default();
        return Err(format!("Claude Code stopped (code {code}): {last}")
            .trim()
            .into());
    }
    result_in(&said)
}

fn program(environment: &Environment) -> Option<PathBuf> {
    let set = environment.own().get("UNCUT_CLAUDE");
    let set = set.filter(|program| !program.is_empty()).map(PathBuf::from);
    set.or_else(|| environment.find_program("claude"))
}

fn couldnt_start(error: std::io::Error) -> String {
    format!("Couldn't start Claude Code: {error}")
}

async fn all_of(output: Option<impl AsyncRead + Unpin>) -> String {
    let mut said = Vec::new();
    if let Some(output) = output {
        let _ = output.take(MOST_SAID).read_to_end(&mut said).await;
    }
    String::from_utf8_lossy(&said).into_owned()
}

/// The last line is the answer as JSON.
fn result_in(said: &str) -> Result<String, String> {
    let last = said.trim().lines().last().unwrap_or_default();
    let answer: Value = serde_json::from_str(last)
        .map_err(|_| "Claude Code's answer wasn't readable.".to_string())?;
    let result = answer["result"].as_str();
    match result.filter(|_| answer["is_error"] != true) {
        Some(result) => Ok(result.to_string()),
        None => {
            let reason = first_units(result.unwrap_or("no answer"), LONGEST_REASON);
            Err(format!("Claude couldn't write it: {reason}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_the_last_line() {
        let said = "a notice\n{\"is_error\":false,\"result\":\"<svg/>\"}\n";
        assert_eq!(result_in(said).unwrap(), "<svg/>");
        let refused = result_in(r#"{"is_error":true,"result":"Credit balance is too low"}"#);
        assert_eq!(
            refused.unwrap_err(),
            "Claude couldn't write it: Credit balance is too low"
        );
        assert_eq!(
            result_in("{}").unwrap_err(),
            "Claude couldn't write it: no answer"
        );
        assert_eq!(
            result_in("hm").unwrap_err(),
            "Claude Code's answer wasn't readable."
        );
    }
}

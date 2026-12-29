//! Drawings and animations by the user's own Claude Code, asked without tools.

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
use uncut_compat::trouble;
use uncut_plugins::generators::drawn::script_in;
use uncut_plugins::generators::{Draws, Film, Status};
use uncut_plugins::{Group, Guard};

use super::animate;
use crate::exports::Drawer;
use crate::plugins::Programs;

const LONGEST: Duration = Duration::from_secs(4 * 60);
const MOST_SAID: u64 = 4 * 1024 * 1024;
const LONGEST_REASON: usize = 300;
const NOT_INSTALLED: &str = "Claude Code isn't installed: the SVG generator writes its pictures \
                             with your Claude Code (Settings shows how to install it).";

const NO_SCRIPT: &str =
    "Claude's answer had no animation in it. Try again, or say more about what to draw.";

pub(super) struct Claude {
    programs: Arc<Programs>,
    drawer: Drawer,
}

impl Claude {
    pub fn new(programs: Arc<Programs>, drawer: Drawer) -> Self {
        Self { programs, drawer }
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
                answer = ask_in_time(&programs, &question, rules) => answer,
            }
        })
    }

    fn animate(
        &self,
        film: Film,
        status: Status,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> {
        let (programs, drawer) = (Arc::clone(&self.programs), self.drawer.clone());
        Box::pin(async move {
            if let Some(script) = &film.script {
                return animate::draw(&drawer, &film, script, &status).await;
            }
            status("Claude writes it…");
            let rules = animate::rules();
            let script = script_of(&programs, &animate::question(&film), &rules).await?;
            let Err(problem) = animate::draw(&drawer, &film, &script, &status).await else {
                return Ok(());
            };
            status("Claude corrects it…");
            let question = animate::question_again(&film, &script, &problem);
            let script = script_of(&programs, &question, &rules).await?;
            animate::draw(&drawer, &film, &script, &status).await
        })
    }
}

async fn script_of(programs: &Programs, question: &str, rules: &str) -> Result<String, String> {
    let answer = ask_in_time(programs, question, rules).await?;
    script_in(&answer).ok_or_else(|| NO_SCRIPT.into())
}

async fn ask_in_time(programs: &Programs, question: &str, rules: &str) -> Result<String, String> {
    let answer = tokio::time::timeout(LONGEST, ask(programs, question, rules)).await;
    answer.unwrap_or_else(|_| Err("Claude didn't answer in 4 minutes.".into()))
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
        tracing::warn!("Claude Code ended with {code}: {last}");
        return Err("Claude Code stopped before it was done. Try again.".into());
    }
    result_in(&said)
}

fn program(environment: &Environment) -> Option<PathBuf> {
    let set = environment.own().get("UNCUT_CLAUDE");
    let set = set.filter(|program| !program.is_empty()).map(PathBuf::from);
    set.or_else(|| environment.find_program("claude"))
}

fn couldnt_start(error: std::io::Error) -> String {
    format!("Couldn't start Claude Code: {}.", trouble::reason(&error))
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

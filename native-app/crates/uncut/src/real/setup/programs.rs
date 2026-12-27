//! Whether Claude Code and Codex are here and signed in. They get what the agents get, so that the
//! answer is the one the chat will have. The account's address is never read.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::{Child, Command};
use tokio::time::timeout;
use uncut_agent::environment::{Environment, KeyPlace, Variables, give};
use uncut_ui::setup::ProgramState;

const PATIENCE: Duration = Duration::from_secs(10);
/// Claude Code may say it is signed out while it renews its token.
const ASK_AGAIN_AFTER: Duration = Duration::from_millis(400);
const LONGEST_ANSWER: u64 = 200_000;

fn program(environment: &Environment, variable: &str, name: &str) -> Option<PathBuf> {
    let named = environment.own().text(variable).filter(|it| !it.is_empty());
    match named {
        Some(path) => Some(PathBuf::from(path)).filter(|path| path.is_file()),
        None => environment.find_program(name),
    }
}

fn command(program: &Path, arguments: &[&str], variables: &Variables) -> Command {
    let mut command = Command::new(program);
    give(&mut command, variables);
    command
        .args(arguments)
        .current_dir("/")
        .stderr(Stdio::null())
        .kill_on_drop(true);
    command
}

/// What it printed. None when it can't be started or takes too long.
async fn printed(mut command: Command) -> Option<String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let output = child.stdout.take()?;
    let read = async {
        let mut text = String::new();
        let mut output = output.take(LONGEST_ANSWER);
        output.read_to_string(&mut text).await.ok()?;
        child.wait().await.ok()?;
        Some(text)
    };
    timeout(PATIENCE, read).await.ok()?
}

/// "2.4.1" from "2.4.1 (Claude Code)" or "codex-cli 0.164.0".
fn version_in(text: &str) -> Option<&str> {
    let mut words = text.split_whitespace();
    words.find(|word| word.starts_with(|first: char| first.is_ascii_digit()) && word.contains('.'))
}

fn capitalised(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|it| it.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

pub async fn claude(environment: &Environment) -> ProgramState {
    let Some(program) = program(environment, "UNCUT_CLAUDE", "claude") else {
        return ProgramState::Missing;
    };
    let variables = environment.of_claude();
    let run = |arguments: &[&str]| printed(command(&program, arguments, &variables));
    let Some(version) = run(&["--version"]).await else {
        return ProgramState::Unsure("Found, but it doesn't answer".to_string());
    };
    let ask = || async {
        let text = run(&["auth", "status", "--json"]).await?;
        serde_json::from_str::<Value>(&text).ok()
    };
    let mut status = ask().await;
    if status.as_ref().is_some_and(|it| it["loggedIn"] == false) {
        tokio::time::sleep(ASK_AGAIN_AFTER).await;
        status = ask().await.or(status);
    }
    let version = version_in(&version).unwrap_or_default().to_string();
    let Some(is_signed_in) = status.as_ref().and_then(|it| it["loggedIn"].as_bool()) else {
        return ProgramState::Unsure(format!("{version}, it doesn't say if it is signed in"));
    };
    match (is_signed_in, status) {
        (true, Some(status)) => {
            let how = claude_account(&status, environment.key_place().as_ref());
            ProgramState::Ready(joined(&version, &how))
        }
        _ => ProgramState::SignedOut,
    }
}

fn joined(version: &str, how: &str) -> String {
    let parts = [version, how].into_iter().filter(|it| !it.is_empty());
    parts.collect::<Vec<_>>().join(", ")
}

/// Who pays, without a name or an address.
fn claude_account(status: &Value, key: Option<&KeyPlace>) -> String {
    let text = |name: &str| status[name].as_str().filter(|it| !it.is_empty());
    match text("authMethod") {
        Some("claude.ai") => match text("subscriptionType") {
            Some(plan) => format!("Claude {} plan", capitalised(plan)),
            None => "Claude account".to_string(),
        },
        Some("api_key") if key.is_some() => "billed to your ANTHROPIC_API_KEY".to_string(),
        Some("api_key") => "billed to your API key".to_string(),
        Some("oauth_token") => "Claude account".to_string(),
        Some("third_party") => format!("through {}", text("apiProvider").unwrap_or("a cloud")),
        _ => "signed in".to_string(),
    }
}

pub async fn codex(environment: &Environment) -> ProgramState {
    let Some(program) = program(environment, "UNCUT_CODEX", "codex") else {
        return ProgramState::Missing;
    };
    let variables = environment.of_codex();
    let version = printed(command(&program, &["--version"], &variables)).await;
    let Some(version) = version else {
        return ProgramState::Unsure("Found, but it doesn't answer".to_string());
    };
    let version = version_in(&version).unwrap_or_default().to_string();
    let mut server = command(&program, &["app-server"], &variables);
    server.stdin(Stdio::piped()).stdout(Stdio::piped());
    let Ok(mut server) = server.spawn() else {
        return ProgramState::Unsure(format!("{version}, it doesn't start"));
    };
    let account = timeout(PATIENCE, codex_account(&mut server)).await;
    server.kill().await.ok();
    match account.ok().flatten() {
        Some(Account::Here(how)) => ProgramState::Ready(joined(&version, &how)),
        Some(Account::SignedOut) => ProgramState::SignedOut,
        None => ProgramState::Unsure(format!("{version}, it doesn't say if it is signed in")),
    }
}

enum Account {
    Here(String),
    SignedOut,
}

async fn codex_account(server: &mut Child) -> Option<Account> {
    let mut input = server.stdin.take()?;
    let output = server.stdout.take()?;
    let who = json!({ "clientInfo": { "name": "uncut", "version": "0" } });
    let asked = [
        json!({ "id": 1, "method": "initialize", "params": who }),
        json!({ "method": "initialized" }),
        json!({ "id": 2, "method": "account/read", "params": {} }),
    ];
    for line in asked {
        let line = format!("{line}\n");
        input.write_all(line.as_bytes()).await.ok()?;
    }
    input.flush().await.ok()?;
    let mut lines = BufReader::new(output.take(LONGEST_ANSWER)).lines();
    while let Some(line) = lines.next_line().await.ok()? {
        let Ok(answer) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if answer["id"] == 2 {
            return answer.get("result").map(account_in);
        }
    }
    None
}

fn account_in(result: &Value) -> Account {
    let account = &result["account"];
    match account["type"].as_str() {
        Some("chatgpt") => Account::Here(match account["planType"].as_str() {
            Some(plan) => format!("ChatGPT {} plan", capitalised(plan)),
            None => "ChatGPT account".to_string(),
        }),
        Some("apiKey") => Account::Here("billed to your OpenAI key".to_string()),
        Some(_) => Account::Here("signed in".to_string()),
        None if result["requiresOpenaiAuth"] == false => {
            Account::Here("with a provider of your own".to_string())
        }
        None => Account::SignedOut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_says_who_pays_and_never_who_it_is() {
        let status = json!({
            "loggedIn": true, "authMethod": "claude.ai", "subscriptionType": "max",
            "email": "someone@example.com",
        });
        assert_eq!(claude_account(&status, None), "Claude Max plan");
        let status = json!({ "authMethod": "third_party", "apiProvider": "bedrock" });
        assert_eq!(claude_account(&status, None), "through bedrock");
        let key = json!({ "authMethod": "api_key" });
        let place = Some(KeyPlace::Environment);
        assert_eq!(
            claude_account(&key, place.as_ref()),
            "billed to your ANTHROPIC_API_KEY"
        );
    }

    #[test]
    fn a_version_is_found_among_other_words() {
        assert_eq!(version_in("2.4.1 (Claude Code)"), Some("2.4.1"));
        assert_eq!(version_in("codex-cli 0.164.0\n"), Some("0.164.0"));
        assert_eq!(version_in("hello"), None);
    }
}

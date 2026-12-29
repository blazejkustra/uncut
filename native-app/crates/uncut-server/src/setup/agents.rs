//! Whether Claude Code and Codex are here and signed in. They get what the agents get, so that the
//! answer is the one the chat will have. Every way of signing in is as good as the others, and the
//! account's address is never passed on.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::Child;
use tokio::time::timeout;
use uncut_agent::environment::{Environment, KeyPlace, Variables};
use uncut_plugins::Group;
use uncut_protocol::{SetupCheck, SetupStatus};

use super::probe::{command, printed, version};
use super::{Known, fix};

const CODEX_PATIENCE: Duration = Duration::from_secs(10);
/// Claude Code may say it is signed out while it renews its token.
const ASK_AGAIN_AFTER: Duration = Duration::from_millis(400);
const LONGEST_ANSWER: u64 = 200_000;
const SIGNED_OUT: &str = "Installed, but not signed in.";

const CLAUDE: Known = Known {
    id: "claude",
    name: "Claude Code",
    is_optional: false,
};
const CODEX: Known = Known {
    id: "codex",
    name: "Codex",
    is_optional: true,
};

fn program(environment: &Environment, variable: &str, name: &str) -> Option<PathBuf> {
    match environment.own().text(variable) {
        Some(path) => Some(PathBuf::from(path)).filter(|path| path.is_file()),
        None => environment.find_program(name),
    }
}

pub async fn claude(environment: &Environment) -> SetupCheck {
    let Some(program) = program(environment, "UNCUT_CLAUDE", "claude") else {
        return CLAUDE.missing(
            "Not installed. Uncut's agent runs your installed Claude Code, with whatever sign-in it uses.",
            fix(
                "Install it, then run claude once to sign in.",
                "curl -fsSL https://claude.ai/install.sh | bash",
            ),
        );
    };
    let variables = environment.of_claude();
    let version = match version(&program, &["--version"], &variables).await {
        Ok(version) => version,
        Err(problem) => return CLAUDE.failed(&program, problem),
    };
    let found = |status, detail: String| CLAUDE.found(&program, version.clone(), status, detail);
    let mut status = claude_status(&program, &variables).await;
    if status.as_ref().is_some_and(|it| it["loggedIn"] == false) {
        tokio::time::sleep(ASK_AGAIN_AFTER).await;
        status = claude_status(&program, &variables).await.or(status);
    }
    let is_signed_in = status.as_ref().and_then(|it| it["loggedIn"].as_bool());
    match (is_signed_in, status) {
        (Some(true), Some(status)) => {
            let account = claude_account(&status, environment.key_place());
            found(SetupStatus::Ready, account)
        }
        (Some(_), _) => SetupCheck {
            fix: fix(
                "Sign in, or set up the API key or cloud provider you use with Claude Code:",
                "claude auth login",
            ),
            ..found(SetupStatus::NeedsLogin, SIGNED_OUT.to_string())
        },
        _ => found(
            SetupStatus::Warning,
            "Found. This version can't say whether it's signed in: run claude once to make sure."
                .to_string(),
        ),
    }
}

async fn claude_status(program: &Path, variables: &Variables) -> Option<Value> {
    let asked = command(program, &["auth", "status", "--json"], variables);
    let (text, _) = printed(asked).await.ok()?;
    serde_json::from_str(&text).ok().filter(Value::is_object)
}

fn capitalised(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|it| it.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// Who pays, without a name or an address.
fn claude_account(status: &Value, key: Option<KeyPlace>) -> String {
    let text = |name: &str| status[name].as_str().filter(|it| !it.is_empty());
    match text("authMethod") {
        Some("claude.ai") => match text("subscriptionType") {
            Some(plan) => format!("Signed in with a Claude account, {} plan", capitalised(plan)),
            None => "Signed in with a Claude account".to_string(),
        },
        Some("api_key") if key == Some(KeyPlace::Environment) => {
            "Signed in with ANTHROPIC_API_KEY from your shell. Usage is billed to that API account; \
             unset it to use your Claude login."
                .to_string()
        }
        Some("api_key") => {
            "Signed in with an API key. Usage is billed to that API account.".to_string()
        }
        Some("oauth_token") => {
            "Signed in with a Claude account, by a token from claude setup-token".to_string()
        }
        Some("third_party") => {
            let provider = text("apiProvider").unwrap_or("a cloud provider");
            format!("Signed in through {provider}, which bills the usage")
        }
        _ => "Signed in".to_string(),
    }
}

pub async fn codex(environment: &Environment) -> SetupCheck {
    let Some(program) = program(environment, "UNCUT_CODEX", "codex") else {
        return CODEX.missing(
            "Not installed. Optional: a second agent, with your ChatGPT plan or an OpenAI API key.",
            fix(
                "Install with npm (or: brew install --cask codex):",
                "npm install -g @openai/codex",
            ),
        );
    };
    let variables = environment.of_codex();
    let version = match version(&program, &["--version"], &variables).await {
        Ok(version) => version,
        Err(problem) => return CODEX.failed(&program, problem),
    };
    let found = |status, detail: &str| CODEX.found(&program, version.clone(), status, detail);
    match ask_codex(&program, &variables).await {
        Some(Some(account)) => found(SetupStatus::Ready, &account),
        Some(None) => SetupCheck {
            fix: fix(
                "Sign in with your ChatGPT plan, or with codex login --with-api-key for an OpenAI key:",
                "codex login",
            ),
            ..found(SetupStatus::NeedsLogin, SIGNED_OUT)
        },
        None => found(
            SetupStatus::Warning,
            "Found, but it couldn't say whether it's signed in: run codex once to make sure.",
        ),
    }
}

/// None when it doesn't answer, and no account when it is signed out.
async fn ask_codex(program: &Path, variables: &Variables) -> Option<Option<String>> {
    let mut server = command(program, &["app-server"], variables);
    server.stdin(Stdio::piped());
    let mut group = Group::start(&mut server).ok()?;
    let account = timeout(CODEX_PATIENCE, codex_account(group.child())).await;
    account.ok().flatten()
}

async fn codex_account(server: &mut Child) -> Option<Option<String>> {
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

fn account_in(result: &Value) -> Option<String> {
    let account = &result["account"];
    match account["type"].as_str() {
        Some("chatgpt") => Some(match account["planType"].as_str() {
            Some(plan) => format!("Signed in with ChatGPT, {} plan", capitalised(plan)),
            None => "Signed in with ChatGPT".to_string(),
        }),
        Some("apiKey") => {
            Some("Signed in with an OpenAI API key. Usage is billed to that account.".to_string())
        }
        Some(_) => Some("Signed in".to_string()),
        None if result["requiresOpenaiAuth"] == false => {
            Some("Ready with the provider of its own settings".to_string())
        }
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_of_signing_in_is_ready_and_says_who_pays() {
        let account = |status: Value| claude_account(&status, None);
        assert_eq!(
            account(
                json!({ "authMethod": "claude.ai", "subscriptionType": "max", "email": "a@b.c" })
            ),
            "Signed in with a Claude account, Max plan"
        );
        assert_eq!(
            account(json!({ "authMethod": "third_party", "apiProvider": "bedrock" })),
            "Signed in through bedrock, which bills the usage"
        );
        let from_shell = claude_account(
            &json!({ "authMethod": "api_key" }),
            Some(KeyPlace::Environment),
        );
        assert!(from_shell.contains("ANTHROPIC_API_KEY"));
        assert_eq!(
            account(json!({ "authMethod": "something new" })),
            "Signed in"
        );
    }
}

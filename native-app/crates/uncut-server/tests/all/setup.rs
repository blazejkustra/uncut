use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use serde_json::{Value, json};
use uncut_server::Options;

use crate::support::{Connection, Server};

const FFMPEG: &str = r#"echo "ffmpeg version 8.1.1 Copyright (c) 2000-2026""#;
const CLAUDE: &str = r#"case "$1" in
--version) echo "2.1.296 (Claude Code)";;
auth) echo '{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"max","email":"private@example.com"}';;
esac"#;

fn install(folder: &Path, name: &str, script: &str) {
    fs::create_dir_all(folder).unwrap();
    let program = folder.join(name);
    fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A server that finds programs in its own `bin` alone.
fn server(more: &[(&str, &str)]) -> Server {
    let more: Vec<(String, OsString)> = more
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).into()))
        .collect();
    Server::start_with(|folder, options| {
        let bin = folder.join("bin");
        let own = [
            ("PATH", bin.clone().into_os_string()),
            ("HOME", folder.join("home").into()),
            ("UNCUT_SHELL_ENV", "off".into()),
            ("ARGENT_BIN", "/nowhere/argent".into()),
        ];
        let own = own.map(|(name, value)| (name.to_string(), value));
        Options {
            tools_path: bin.into(),
            agent_variables: own.into_iter().chain(more).collect(),
            ..options
        }
    })
}

fn look_at(client: &mut Connection, id: &str) -> Value {
    client.ok("setup.check", json!({ "only": [id] }))[0].take()
}

#[test]
fn what_is_here_is_ready_and_the_account_stays_private() {
    let server = server(&[]);
    let bin = server.folder.path().join("bin");
    install(&bin, "claude", CLAUDE);
    install(&bin, "ffmpeg", FFMPEG);
    install(&bin, "ffprobe", FFMPEG);
    install(&bin, "whisper-cli", "echo 'whisper.cpp version: 1.9.5'");
    let rows = server.connect().ok("setup.check", json!({}));
    let known = rows.as_array().unwrap().iter();
    let known: Vec<_> = known
        .map(|it| json!([it["id"], it["status"], it["version"]]))
        .collect();
    assert_eq!(
        Value::from(known),
        json!([
            ["claude", "ready", "2.1.296"],
            ["codex", "missing", null],
            ["argent", "missing", null],
            ["ffmpeg", "ready", "8.1.1"],
            ["whisper", "ready", "1.9.5"],
        ])
    );
    assert_eq!(
        rows[0]["detail"],
        "Signed in with a Claude account, Max plan"
    );
    assert_eq!(rows[1]["fix"]["command"], "npm install -g @openai/codex");
    assert!(!rows.to_string().contains("private@example.com"));
}

#[test]
fn a_program_that_is_installed_while_uncut_runs_is_found() {
    let server = server(&[]);
    let bin = server.folder.path().join("bin");
    let mut client = server.connect();
    assert_eq!(look_at(&mut client, "ffmpeg")["status"], "missing");
    install(&bin, "ffprobe", FFMPEG);
    let half = look_at(&mut client, "ffmpeg")["detail"].to_string();
    assert!(half.contains("ffmpeg not found."), "{half}");
    install(&bin, "ffmpeg", FFMPEG);
    assert_eq!(look_at(&mut client, "ffmpeg")["status"], "ready");
}

#[test]
fn a_signed_out_program_says_how_to_sign_in() {
    let server = server(&[]);
    let bin = server.folder.path().join("bin");
    let signed_out = r#"[ "$1" = auth ] && echo '{"loggedIn":false}' && exit 1; echo 2.1.0"#;
    install(&bin, "claude", signed_out);
    let signed_out = r#"[ "$1" = --version ] && echo "codex-cli 0.164.0" && exit
while read -r line; do
  case "$line" in *account/read*) echo '{"id":2,"result":{"account":null,"requiresOpenaiAuth":true}}';; esac
done"#;
    install(&bin, "codex", signed_out);
    let mut client = server.connect();
    for (id, command) in [("claude", "claude auth login"), ("codex", "codex login")] {
        let row = look_at(&mut client, id);
        assert_eq!(row["status"], "needs-login", "{row}");
        assert_eq!(row["fix"]["command"], command);
    }
}

#[test]
fn a_program_that_hangs_costs_only_its_own_row_and_tools_get_no_key() {
    let server = server(&[("ANTHROPIC_API_KEY", "sk-SECRET")]);
    let bin = server.folder.path().join("bin");
    let seen = server.folder.path().join("seen");
    install(&bin, "claude", "/bin/sleep 60");
    let tell = format!("/usr/bin/env >> '{}'; echo 1.2.3", seen.display());
    install(&bin, "whisper-cli", &tell);
    install(&bin, "ffprobe", "exit 1");
    install(&bin, "ffmpeg", "exit 3");
    let asked = json!({ "only": ["claude", "ffmpeg", "whisper"] });
    let rows = server.connect().ok("setup.check", asked);
    let place = if cfg!(target_os = "macos") {
        "Mac"
    } else {
        "server"
    };
    let states = [0, 1, 2].map(|row| json!([rows[row]["status"], rows[row]["detail"]]));
    assert_eq!(
        json!(states),
        json!([
            ["error", "Found, but it didn't answer within 6 s."],
            ["error", "Found, but it failed (exit code 3)."],
            ["ready", format!("Transcribes speech on this {place}.")],
        ])
    );
    assert!(!fs::read_to_string(seen).unwrap().contains("SECRET"));
}

#[test]
fn the_first_start_is_done_once() {
    let server = server(&[]);
    let mut client = server.connect();
    let done = |is_done: bool| json!({ "onboarded": is_done });
    assert_eq!(client.ok("setup.state", json!({})), done(false));
    assert_eq!(client.ok("setup.complete", json!({})), done(true));
    assert_eq!(client.ok("setup.state", json!({})), done(true));
}

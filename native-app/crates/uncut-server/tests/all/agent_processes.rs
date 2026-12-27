//! The programs that a running Uncut starts: what they are given, and that they end with it.

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::support::{Connection, TOKEN};
use serde_json::{Value, json};

const PATIENCE: Duration = Duration::from_secs(15);

pub struct Running {
    process: Child,
    folder: PathBuf,
}

impl Running {
    pub fn start(folder: &Path, variables: &[(&str, &str)]) -> (Self, Connection) {
        let folder = folder.canonicalize().unwrap();
        fs::create_dir_all(folder.join("home")).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_uncut-server"));
        command.arg("--data-dir").arg(folder.join("data"));
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap());
        command
            .env("HOME", folder.join("home"))
            .env("UNCUT_TOKEN", TOKEN);
        command
            .env("UNCUT_SHELL_ENV", "off")
            .envs(variables.iter().copied());
        command.stdout(Stdio::piped()).stderr(Stdio::null());
        let mut process = command.spawn().unwrap();
        let mut line = String::new();
        BufReader::new(process.stdout.as_mut().unwrap())
            .read_line(&mut line)
            .unwrap();
        let ready: Value = serde_json::from_str(&line).unwrap();
        let port = ready["port"].as_u64().unwrap().try_into().unwrap();
        let mut client = Connection::to(SocketAddr::from(([127, 0, 0, 1], port)), TOKEN);
        client.ok(
            "project.create",
            json!({ "parentDir": folder, "name": "Film" }),
        );
        (Self { process, folder }, client)
    }

    pub fn end(&mut self, signal: &str) {
        let id = self.process.id().to_string();
        assert!(
            Command::new("kill")
                .args([signal, &id])
                .status()
                .unwrap()
                .success()
        );
        self.process.wait().unwrap();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn is_running(pid: u64) -> bool {
    let answer = Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output();
    let state = String::from_utf8(answer.unwrap().stdout).unwrap();
    !state.trim().is_empty() && !state.starts_with('Z')
}

fn wait_for<T>(what: &str, find: impl Fn() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = find() {
            return found;
        }
        assert!(start.elapsed() < PATIENCE, "waited in vain: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// An agent at work, with the ids of its program and of the bridge that the program started.
fn programs_after(signal: &str) {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let (plan, log) = (work.join("plan.json"), work.join("prompts.jsonl"));
    fs::write(
        &plan,
        json!([[{ "text": "Busy" }, { "sleep": 600_000 }]]).to_string(),
    )
    .unwrap();
    let claude = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/helpers/fake-claude.ts");
    let variables = [
        ("UNCUT_CLAUDE", claude.to_str().unwrap()),
        ("FAKE_PLAN", plan.to_str().unwrap()),
        ("FAKE_PROMPT_LOG", log.to_str().unwrap()),
        ("FAKE_LINGER", "1"),
    ];
    let (mut running, mut client) = Running::start(folder.path(), &variables);
    client.ok("agent.send", json!({ "prompt": "Work long" }));
    let ids = wait_for("the agent's program", || {
        let entry: Value =
            serde_json::from_str(fs::read_to_string(&log).ok()?.lines().next()?).ok()?;
        Some([entry["pid"].as_u64()?, entry["mcpPid"].as_u64()?])
    });
    assert!(ids.iter().all(|id| is_running(*id)));
    running.end(signal);
    wait_for("the end of the agent's programs", || {
        ids.iter().all(|id| !is_running(*id)).then_some(())
    });
}

#[test]
fn an_agents_programs_end_when_uncut_quits() {
    programs_after("-TERM");
}

#[test]
fn an_agents_programs_end_when_uncut_is_killed() {
    programs_after("-KILL");
}

/// A `claude` that is asked for one drawing and never answers, with a program of its own.
#[test]
fn a_drawing_in_the_making_ends_when_uncut_is_killed() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let (claude, log) = (work.join("claude"), work.join("ids"));
    let script = format!(
        "#!/bin/sh\nsleep 600 &\necho $$ $! > '{0}.part'\nmv '{0}.part' '{0}'\nwait\n",
        log.display()
    );
    fs::write(&claude, script).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    let variables = [
        ("UNCUT_CLAUDE", claude.to_str().unwrap()),
        ("UNCUT_KEYS", "memory"),
    ];
    let (mut running, mut client) = Running::start(folder.path(), &variables);
    let request = json!({ "generator": "generate.svg", "prompt": "A sun", "kind": "image" });
    client.ok("generate.start", request);
    let ids: Vec<u64> = wait_for("the program that draws", || {
        let said = fs::read_to_string(&log).ok()?;
        Some(
            said.split_whitespace()
                .map(|id| id.parse().unwrap())
                .collect(),
        )
    });
    assert!(ids.len() == 2 && ids.iter().all(|id| is_running(*id)));
    running.end("-KILL");
    wait_for("the end of the program that draws", || {
        ids.iter().all(|id| !is_running(*id)).then_some(())
    });
}

/// A program that writes down the names of its variables, and nothing of what they say.
fn write_names(program: &Path, log: &Path) {
    let log = log.display();
    let script = format!("#!/bin/sh\n/usr/bin/env | /usr/bin/cut -d= -f1 >> '{log}'\nexit 1\n");
    fs::write(program, script).unwrap();
    fs::set_permissions(program, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Names only: what a variable says is never looked at.
#[test]
fn programs_that_arent_agents_get_no_key() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let tools = work.join("tools");
    fs::create_dir(&tools).unwrap();
    let (media_log, shell_log) = (work.join("media-names"), work.join("shell-names"));
    write_names(&tools.join("ffprobe"), &media_log);
    write_names(&tools.join("ffmpeg"), &media_log);
    write_names(&tools.join("zsh"), &shell_log);
    let keys = [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "OPENAI_API_KEY",
        "GEMINI_API_KEY",
        "ELEVENLABS_API_KEY",
        "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY",
        "GITHUB_TOKEN",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "UNCUT_TOKEN",
    ];
    let mut variables: Vec<_> = keys.iter().map(|name| (*name, "1")).collect();
    variables.retain(|(name, _)| *name != "UNCUT_TOKEN");
    let (path, shell) = (
        tools.display().to_string(),
        tools.join("zsh").display().to_string(),
    );
    variables.extend([
        ("PATH", path.as_str()),
        ("SHELL", &shell),
        ("UNCUT_SHELL_ENV", "on"),
    ]);
    let (running, mut client) = Running::start(folder.path(), &variables);
    let clip = running.folder.join("clip.mp4");
    fs::write(&clip, [0; 64]).unwrap();
    client.ok("media.import", json!({ "paths": [clip] }));
    for log in [&media_log, &shell_log] {
        let names = wait_for("the names", || {
            fs::read_to_string(log)
                .ok()
                .filter(|names| names.contains("PATH"))
        });
        let names: BTreeSet<_> = names.lines().collect();
        let leaked: Vec<_> = keys.iter().filter(|name| names.contains(*name)).collect();
        assert!(leaked.is_empty(), "{} has {leaked:?}", log.display());
    }
}

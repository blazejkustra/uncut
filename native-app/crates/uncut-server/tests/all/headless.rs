use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::support::{Connection, authorised, http, insert_title, titles};
use serde_json::{Value, json};

const PROGRAM: &str = env!("CARGO_BIN_EXE_uncut-server");

struct Headless {
    process: Child,
    ready: Value,
}

fn command(folder: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(PROGRAM);
    command
        .env_remove("UNCUT_TOKEN")
        .env_remove("UNCUT_PUBLIC_URL")
        .env("UNCUT_SHELL_ENV", "off")
        .arg("--data-dir")
        .arg(folder.join("data"))
        .args(arguments)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn start(command: &mut Command) -> Headless {
    let mut process = command.spawn().unwrap();
    let mut line = String::new();
    let stdout = process.stdout.as_mut().unwrap();
    BufReader::new(stdout).read_line(&mut line).unwrap();
    let ready = serde_json::from_str(&line);
    Headless {
        process,
        ready: ready.unwrap_or_else(|_| panic!("no ready line: {line:?}")),
    }
}

impl Headless {
    fn address(&self) -> SocketAddr {
        let port = self.ready["port"].as_u64().unwrap().try_into().unwrap();
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    /// Asks it to stop as systemd and Docker do, and returns what it wrote to stderr.
    fn stop(mut self) -> String {
        let start = Instant::now();
        let id = self.process.id().to_string();
        assert!(Command::new("kill").arg(&id).status().unwrap().success());
        assert!(self.process.wait().unwrap().success());
        assert!(start.elapsed() < Duration::from_millis(1500));
        let mut errors = String::new();
        let stderr = self.process.stderr.as_mut().unwrap();
        stderr.read_to_string(&mut errors).unwrap();
        errors
    }
}

impl Drop for Headless {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn token(folder: &Path) -> String {
    let text = fs::read_to_string(folder.join("data/server-token")).unwrap();
    text.trim().to_string()
}

fn refused(command: &mut Command) -> (Option<i32>, String) {
    let Output { status, stderr, .. } = command.output().unwrap();
    (status.code(), String::from_utf8_lossy(&stderr).into_owned())
}

#[test]
fn a_project_is_edited_undone_and_undone_again_after_a_restart() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = json!({ "dir": work.join("Film.uncut") });
    let first = start(&mut command(&work, &[]));
    let mut client = Connection::to(first.address(), &token(&work));
    client.ok(
        "project.create",
        json!({ "parentDir": work, "name": "Film" }),
    );
    for (at, id) in ["a", "b", "c"].into_iter().enumerate() {
        let op = insert_title(id, u32::try_from(at).unwrap() * 30);
        client.ok("project.edit", json!({ "ops": [op] }));
    }
    assert_eq!(titles(&client.ok("project.undo", json!({}))), ["a", "b"]);
    first.stop();
    let again = start(&mut command(&work, &[]));
    let mut client = Connection::to(again.address(), &token(&work));
    let opened = client.ok("project.open", film);
    assert_eq!(titles(&opened), ["a", "b"]);
    assert_eq!(
        (&opened["canUndo"], &opened["canRedo"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(titles(&client.ok("project.undo", json!({}))), ["a"]);
    assert_eq!(titles(&client.ok("project.redo", json!({}))), ["a", "b"]);
    assert_eq!(
        titles(&client.ok("project.redo", json!({}))),
        ["a", "b", "c"]
    );
    assert_eq!(client.ok("recents.list", json!({}))[0]["name"], "Film");
    again.stop();
    let log = fs::read_to_string(work.join("data/server.log")).unwrap();
    assert_eq!(log.matches("started, version").count(), 2, "{log}");
    assert_eq!(log.matches("asked to stop").count(), 2, "{log}");
    assert!(!log.contains(&token(&work)), "{log}");
}

#[test]
fn it_can_be_stopped_as_soon_as_it_is_ready() {
    let folder = tempfile::tempdir().unwrap();
    for _ in 0..20 {
        start(&mut command(folder.path(), &[])).stop();
    }
}

#[test]
fn the_token_is_kept_and_shown_on_stderr_only() {
    let folder = tempfile::tempdir().unwrap();
    let first = start(&mut command(folder.path(), &[]));
    let made = token(folder.path());
    assert_eq!(first.ready["ready"], true);
    assert!(!first.ready.to_string().contains(&made));
    let file = folder.path().join("data/server-token");
    let mode = fs::metadata(file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let port = first.ready["port"].clone();
    let errors = first.stop();
    let link = format!("uncut://pair?url=http%3A%2F%2F127.0.0.1%3A{port}&token={made}");
    assert!(errors.contains(&link), "{errors}");
    let again = start(&mut command(folder.path(), &[]));
    assert_eq!(token(folder.path()), made);
    again.stop();
}

#[test]
fn a_token_from_the_environment_is_used_and_not_kept() {
    let folder = tempfile::tempdir().unwrap();
    let mut started = command(folder.path(), &[]);
    let server = start(started.env("UNCUT_TOKEN", crate::support::TOKEN));
    assert_eq!(authorised(server.address(), "/api/ping").status, 200);
    assert_eq!(http(server.address(), "/api/ping", &[]).status, 401);
    assert!(!folder.path().join("data/server-token").exists());
    server.stop();
}

#[test]
fn a_weak_token_is_refused_beyond_this_computer() {
    let folder = tempfile::tempdir().unwrap();
    for host in ["0.0.0.0", "::", "127.evil.example"] {
        let mut weak = command(folder.path(), &["--host", host]);
        let (code, errors) = refused(weak.env("UNCUT_TOKEN", "short"));
        assert_eq!(code, Some(1), "{host}: {errors}");
        assert!(errors.contains("refusing to listen on"), "{errors}");
    }
    let wide = start(&mut command(folder.path(), &["--host", "0.0.0.0"]));
    assert!(wide.stop().contains("Warning: plain http, not encrypted"));
}

#[test]
fn the_last_of_two_hosts_wins() {
    let folder = tempfile::tempdir().unwrap();
    let hosts = ["--host", "0.0.0.0", "--host", "127.0.0.1", "--port=0"];
    let server = start(&mut command(folder.path(), &hosts));
    assert_eq!(server.ready["host"], "127.0.0.1");
    server.stop();
}

#[test]
fn flags_that_mean_nothing_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    for flags in [
        &["--port", "http"][..],
        &["--port", "70000"],
        &["--host"],
        &["--host", "--port"],
        &["--what"],
    ] {
        assert_eq!(
            refused(&mut command(folder.path(), flags)).0,
            Some(2),
            "{flags:?}"
        );
    }
}

#[test]
fn a_broken_token_file_is_not_replaced() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("my-token");
    fs::write(&file, "hello").unwrap();
    let flag = format!("--token-file={}", file.display());
    let (code, errors) = refused(&mut command(folder.path(), &[&flag]));
    assert_eq!(code, Some(1));
    assert!(
        errors.contains("doesn't hold a token Uncut made"),
        "{errors}"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "hello");
}

//! Exports of `uncut mcp`: a call answers in time, and nothing stays behind when the agent goes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;
use uncut_protocol::{ProjectAt, ProjectOpen, call as ask};
use uncut_store::FileLock;

use crate::support::alone::{Alone, command, film};
use crate::support::{insert_title, service};

const PATIENCE: Duration = Duration::from_secs(20);

struct Exporting {
    folder: TempDir,
    film: PathBuf,
    agent: Alone,
    /// Of `call_status`.
    call: Value,
}

impl Exporting {
    /// An export of a film with so many seconds that its call no longer waits for.
    fn begin(seconds: u32) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let work = folder.path().canonicalize().unwrap();
        let film = film(&work, "Long");
        let mut agent = alone(&work, &film);
        let base = agent.revision();
        let titles = [insert_title("begin", 0), insert_title("end", seconds * 30)];
        agent.edit(&base, &titles, "Titles").ok();
        let mut this = Self {
            folder,
            film,
            agent,
            call: Value::Null,
        };
        this.export();
        this
    }

    fn export(&mut self) -> u64 {
        let asked = json!({ "preset": "draft", "loudness": "off", "folder": self.movies() });
        let id = self.agent.begin("export_video", asked);
        let begun = self.agent.said(id).ok().json();
        assert_eq!(begun["running"], "export_video", "{begun}");
        self.call = begun["call"].clone();
        id
    }

    fn work(&self) -> PathBuf {
        self.folder.path().canonicalize().unwrap()
    }

    fn movies(&self) -> PathBuf {
        self.work().join("home/Movies")
    }

    fn made(&self) -> Vec<PathBuf> {
        let files = fs::read_dir(self.movies()).unwrap();
        files.map(|file| file.unwrap().path()).collect()
    }

    /// The programs that work for the export.
    #[track_caller]
    fn helpers(&self) -> Vec<String> {
        let since = Instant::now();
        loop {
            let helpers = started_by(&self.agent.process.id().to_string());
            if !helpers.is_empty() {
                return helpers;
            }
            assert!(since.elapsed() < PATIENCE, "nothing exports");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[track_caller]
    fn assert_nothing_stays(&self, helpers: &[String]) {
        let since = Instant::now();
        while let Some(helper) = helpers.iter().find(|helper| is_running(helper)) {
            assert!(since.elapsed() < PATIENCE, "{helper} still runs");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn alone(work: &Path, film: &Path) -> Alone {
    let at = film.display().to_string();
    let mut command = command(work, &["--project", &at, "--allow", "export"]);
    command
        .env("UNCUT_CALL_WAIT_MS", "800")
        .env("UNCUT_EXTERNAL_IDLE_MS", "300");
    Alone::of(&mut command)
}

fn started_by(process: &str) -> Vec<String> {
    let listed = Command::new("pgrep").args(["-P", process]).output();
    let listed = String::from_utf8(listed.unwrap().stdout).unwrap();
    let children = listed.lines().map(str::to_string);
    let with_theirs = |child: String| {
        let mut all = started_by(&child);
        all.push(child);
        all
    };
    children.flat_map(with_theirs).collect()
}

fn is_running(process: &str) -> bool {
    let shown = Command::new("ps").args(["-p", process]).output();
    shown.unwrap().status.success()
}

fn is_held(film: &Path) -> bool {
    FileLock::holder(&film.join(".cache/open")).is_some()
}

#[test]
fn a_call_answers_in_time_and_the_export_goes_on_to_its_end() {
    let mut export = Exporting::begin(150);
    let busy = export.agent.call("export_video", json!({}));
    busy.refused(&["already running"]);
    let app = service(&export.work().join("app"));
    let at = ProjectAt {
        dir: export.film.display().to_string(),
    };
    thread::sleep(Duration::from_millis(500));
    assert!(is_held(&export.film));
    let which = json!({ "call": export.call });
    let mut last: Value = json!({});
    let mut progress = Vec::new();
    while last["saved"].is_null() {
        last = export.agent.call("call_status", which.clone()).ok().json();
        progress.extend(last["progress"].as_u64());
    }
    assert!(progress.is_sorted() && !progress.is_empty(), "{progress:?}");
    export.agent.call("call_status", which).refused(&["once"]);
    assert_eq!(
        export.made(),
        [PathBuf::from(last["saved"].as_str().unwrap())]
    );
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let opened = runtime.block_on(ask::<ProjectOpen>(&app.client(), at));
    opened.unwrap();
}

#[test]
fn an_agent_cancels_its_export_and_the_window_that_waited_gets_the_project() {
    let mut export = Exporting::begin(1800);
    let helpers = export.helpers();
    let app = Arc::new(service(&export.work().join("app")));
    let at = ProjectAt {
        dir: export.film.display().to_string(),
    };
    assert!(app.has_room());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let opening = runtime.spawn(ask::<ProjectOpen>(&app.client(), at));
    let since = Instant::now();
    while app.has_room() {
        assert!(since.elapsed() < PATIENCE, "it never waits");
        thread::sleep(Duration::from_millis(10));
    }
    let which = json!({ "call": export.call, "cancel": true });
    let cancelled = export.agent.call("call_status", which).ok().json();
    assert_eq!(cancelled["cancelled"], "export_video", "{cancelled}");
    runtime.block_on(opening).unwrap().unwrap();
    export.assert_nothing_stays(&helpers);
    assert!(export.made().is_empty(), "{:?}", export.made());
}

#[test]
fn a_client_that_cancels_its_request_ends_the_export() {
    let mut export = Exporting::begin(1800);
    let which = json!({ "call": export.call });
    export.agent.call("call_status", which.clone()).ok();
    let helpers = export.helpers();
    let waiting = export.agent.begin("call_status", which.clone());
    export.agent.cancel(waiting);
    export.assert_nothing_stays(&helpers);
    export.agent.call("call_status", which).refused(&["once"]);
    let again = export.export();
    let helpers = export.helpers();
    export.agent.cancel(again);
    export.assert_nothing_stays(&helpers);
    assert!(export.made().is_empty(), "{:?}", export.made());
}

#[test]
fn an_agent_that_goes_away_takes_its_export_along() {
    let mut export = Exporting::begin(1800);
    let helpers = export.helpers();
    export.agent.hang_up();
    export.agent.end(PATIENCE);
    export.assert_nothing_stays(&helpers);
    assert!(!is_held(&export.film));
    assert!(export.made().is_empty(), "{:?}", export.made());
}

#[test]
fn a_project_is_free_again_after_the_program_was_stopped_or_killed() {
    let mut export = Exporting::begin(1800);
    for signal in ["-TERM", "-HUP", "-KILL"] {
        let helpers = export.helpers();
        let id = export.agent.process.id().to_string();
        let sent = Command::new("kill").args([signal, &id]).status().unwrap();
        assert!(sent.success());
        export.agent.end(PATIENCE);
        export.assert_nothing_stays(&helpers);
        let lock = export.film.join(".cache/open.lock");
        assert_eq!(lock.exists(), signal == "-KILL", "{signal}");
        export.agent = alone(&export.work(), &export.film);
        export.export();
    }
}

//! `uncut mcp`: Claude Code and Codex use Uncut's tools with the app closed.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::runtime::Runtime;
use uncut_protocol::{
    AgentSubscribe, Nothing, ProjectAt, ProjectClose, ProjectOpen, call as ask, subscribe,
};
use uncut_server::Service;
use uncut_server::outside::{Forward, Gateway, OutsideDoor, folder_asked_for, not_open_here};
use uncut_store::{FileLock, Recents};

use crate::support::alone::{Alone, command, film};
use crate::support::{insert_title, read_project, service, titles};

const SOON: Duration = Duration::from_secs(5);

fn titles_in(film: &Path) -> Vec<String> {
    titles(&json!({ "project": read_project(film) }))
}

fn probed(file: &str) -> Value {
    let probed = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-of",
            "json",
            "-show_streams",
            "-show_format",
        ])
        .arg(file)
        .output()
        .unwrap();
    serde_json::from_slice(&probed.stdout).unwrap()
}

#[test]
fn a_film_is_opened_edited_undone_and_exported_without_the_app() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "My film");
    let mut agent = Alone::start(&work, &[]);
    let hello = agent.ask("initialize", json!({ "protocolVersion": "2025-06-18" }));
    assert_eq!(hello["result"]["serverInfo"]["name"], "uncut");
    agent.write(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    let names = agent.tools();
    for tool in [
        "project_open",
        "timeline_edit",
        "project_undo",
        "project_redo",
        "export_video",
    ] {
        assert!(names.contains(&tool.to_string()), "{tool}");
    }
    assert!(!names.contains(&"argent_boot".to_string()));

    let nowhere = work.join("Nowhere.uncut");
    agent
        .call("project_read", json!({}))
        .refused(&["project_open"]);
    agent
        .call("project_open", json!({ "path": nowhere }))
        .refused(&["Nowhere.uncut"]);
    agent.call("project_open", json!({ "path": film })).ok();
    agent.title("one", 0);
    agent.title("two", 30);
    assert_eq!(titles_in(&film), ["one", "two"]);

    let undone = agent.call("project_undo", json!({})).ok();
    assert!(undone.text.contains("Title two"), "{}", undone.text);
    assert_eq!(titles_in(&film), ["one"]);
    agent.call("project_undo", json!({})).ok();
    assert!(titles_in(&film).is_empty());
    agent.call("project_undo", json!({})).refused(&["nothing"]);
    agent.call("project_redo", json!({})).ok();
    let redone = agent.call("project_redo", json!({})).ok().json();
    assert_eq!(titles_in(&film), ["one", "two"]);
    agent.call("project_redo", json!({})).refused(&["nothing"]);
    let three = insert_title("three", 60);
    agent
        .edit(&redone["revision"], &[three], "Title three")
        .ok();
    assert_eq!(titles_in(&film), ["one", "two", "three"]);

    let movies = work.join("home/Movies");
    let export = json!({ "preset": "draft", "loudness": "off", "folder": movies });
    agent
        .call("export_video", export.clone())
        .refused(&["--allow export", "without a window"]);
    assert_eq!(fs::read_dir(&movies).unwrap().count(), 0);
    agent.hang_up();
    agent.end(SOON);

    let at = film.display().to_string();
    let mut agent = Alone::start(&work, &["--project", &at, "--allow", "export"]);
    let saved = agent.call("export_video", export).ok().json();
    let probed = probed(saved["saved"].as_str().unwrap());
    let seconds: f64 = probed["format"]["duration"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((seconds - 3.0).abs() < 0.1, "{probed}");
    assert_eq!(probed["streams"][0]["codec_type"], "video", "{probed}");
    let other = self::film(&work, "Other");
    agent
        .call("project_open", json!({ "path": other }))
        .refused(&["--project"]);
    agent.call("project_open", json!({ "path": film })).ok();
}

#[test]
fn a_kind_of_card_that_is_not_there_ends_the_start() {
    let folder = tempfile::tempdir().unwrap();
    let output = command(folder.path(), &["--allow", "export,everything"])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{errors}");
    assert!(output.stdout.is_empty());
    for word in ["everything", "export", "generate", "edit"] {
        assert!(errors.contains(word), "{errors}");
    }
}

fn now<T>(work: impl Future<Output = T>) -> T {
    Runtime::new().unwrap().block_on(work)
}

/// The owner in the project's lock.
fn owner(film: &Path) -> Option<u32> {
    FileLock::holder(&film.join(".cache/open"))
}

fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    let since = Instant::now();
    while !is_so() {
        assert!(since.elapsed() < Duration::from_secs(20), "never {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Puts a title in beside others who edit too: reads again whenever one was faster.
fn title_among_others(agent: &mut Alone, id: &str, start: u32) {
    for _ in 0..20 {
        let base = agent.revision();
        let said = agent.edit(&base, &[insert_title(id, start)], id);
        if !said.has_failed {
            return;
        }
        let is_told_to_read = ["again", "Call project_read"]
            .iter()
            .any(|words| said.text.contains(words));
        assert!(is_told_to_read, "{}", said.text);
    }
    panic!("{id} never got in");
}

#[test]
fn two_agents_and_the_app_take_turns_and_lose_no_edit() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Shared");
    let at = film.display().to_string();
    let start = || {
        let mut command = command(&work, &["--project", &at]);
        Alone::of(command.env("UNCUT_EXTERNAL_IDLE_MS", "400"))
    };
    let (mut first, mut second) = (start(), start());
    thread::scope(|scope| {
        for (agent, name, from) in [(&mut first, "a", 0), (&mut second, "b", 300)] {
            scope.spawn(move || {
                for number in 0..5 {
                    title_among_others(agent, &format!("{name}{number}"), from + number * 30);
                }
            });
        }
    });
    let mut all = titles_in(&film);
    all.sort();
    let every = ["a0", "a1", "a2", "a3", "a4", "b0", "b1", "b2", "b3", "b4"];
    assert_eq!(all, every);

    title_among_others(&mut second, "last-of-b", 870);
    title_among_others(&mut first, "last-of-a", 900);
    second
        .call("project_undo", json!({}))
        .refused(&["last-of-a"]);
    let read = first.revision();
    wait_until("let go", || owner(&film).is_none());
    first
        .edit(&read, &[insert_title("rested", 990)], "Rested")
        .ok();
    assert_eq!(owner(&film), Some(first.process.id()));

    let app = service(&work.join("app"));
    let since = Instant::now();
    let open = now(ask::<ProjectOpen>(
        &app.client(),
        ProjectAt { dir: at.clone() },
    ));
    assert_eq!(open.unwrap().project.tracks[0].items.len(), 13);
    assert!(
        since.elapsed() < Duration::from_secs(2),
        "{:?}",
        since.elapsed()
    );
    assert_eq!(owner(&film), Some(std::process::id()));
    first
        .call("project_read", json!({}))
        .refused(&["Let agents outside Uncut", "Settings"]);
    now(ask::<ProjectClose>(&app.client(), Nothing {})).unwrap();
    first.call("project_undo", json!({})).ok();
    first.call("project_undo", json!({})).ok();
    first
        .call("project_undo", json!({}))
        .refused(&["last-of-b"]);
}

#[test]
fn an_agent_that_opens_a_project_puts_it_first_in_the_recent_ones_and_its_work_doesnt() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let (film, of_user) = (film(&work, "Film"), film(&work, "Of the user"));
    let recents = Recents::in_folder(&work.join("data"));
    let first = || recents.list()[0].name.clone();
    let mut agent = Alone::of(command(&work, &[]).env("UNCUT_EXTERNAL_IDLE_MS", "200"));
    for start in [0, 30] {
        agent.call("project_open", json!({ "path": film })).ok();
        assert_eq!(first(), "Film");
        recents.touch(&of_user, "Of the user");
        agent.title(&format!("at-{start}"), start);
        wait_until("let go", || owner(&film).is_none());
        assert_eq!(first(), "Of the user");
        agent.revision();
        assert_eq!(first(), "Of the user");
    }
}

#[test]
fn a_project_that_the_app_has_is_worked_on_in_its_own_window() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let films = [film(&work, "Mine"), film(&work, "Front")];
    let windows = Arc::new(films.each_ref().map(|film| {
        let window = service(&work.join("app"));
        let at = ProjectAt {
            dir: film.display().to_string(),
        };
        now(ask::<ProjectOpen>(&window.client(), at)).unwrap();
        window
    }));
    let door = OutsideDoor::in_folder(&work.join("data"));
    door.set_open(true).unwrap();
    let routed = Arc::clone(&windows);
    let forward: Forward = Arc::new(move |message| {
        let window = match folder_asked_for(&message) {
            Some(folder) => routed
                .iter()
                .find(|it| it.open_folder().as_ref() == Some(&folder)),
            None => Some(&routed[1]),
        };
        match window {
            Some(window) => window.answer_outside(message),
            None => Box::pin(async move { Some(not_open_here(&message)) }),
        }
    });
    let token = door.token().unwrap();
    let runtime = Runtime::new().unwrap();
    let gateway = runtime.block_on(Gateway::open(0, token, forward)).unwrap();
    let port = gateway.port().to_string();
    let mut command = command(&work, &["--project", &films[0].display().to_string()]);
    let mut agent = Alone::of(command.env("UNCUT_MCP_PORT", &port));

    agent.title("seen", 0);
    agent.title("unwanted", 30);
    agent.call("project_undo", json!({})).ok();
    assert_eq!(titles_in(&films[0]), ["seen"]);
    assert!(titles_in(&films[1]).is_empty());
    assert_eq!(owner(&films[0]), Some(std::process::id()));

    door.set_open(false).unwrap();
    agent
        .call("project_read", json!({}))
        .refused(&["Let agents outside Uncut", "Settings"]);
    door.set_open(true).unwrap();
    agent.title("again", 30);
    let window = &windows[0];
    now(ask::<ProjectClose>(&window.client(), Nothing {})).unwrap();
    agent.title("alone", 60);
    assert_eq!(owner(&films[0]), Some(agent.process.id()));
    assert_eq!(titles_in(&films[0]), ["seen", "again", "alone"]);
}

/// A window of the app that lets agents in.
struct App {
    gateway: Gateway,
    _runtime: Runtime,
    door: OutsideDoor,
    window: Arc<Service>,
}

impl App {
    fn new(work: &Path) -> Self {
        let window = Arc::new(service(&work.join("app")));
        let door = OutsideDoor::in_folder(&work.join("data"));
        let front = Arc::clone(&window);
        let forward: Forward = Arc::new(move |message| front.answer_outside(message));
        let token = door.token().unwrap();
        let runtime = Runtime::new().unwrap();
        let gateway = runtime.block_on(Gateway::open(0, token, forward)).unwrap();
        Self {
            window,
            door,
            gateway,
            _runtime: runtime,
        }
    }

    fn open(&self, film: &Path) {
        let dir = film.display().to_string();
        now(ask::<ProjectOpen>(&self.window.client(), ProjectAt { dir })).unwrap();
    }

    fn close(&self) {
        now(ask::<ProjectClose>(&self.window.client(), Nothing {})).unwrap();
    }

    fn agent(&self, work: &Path) -> Alone {
        let mut command = command(work, &[]);
        command
            .env("UNCUT_MCP_PORT", self.gateway.port().to_string())
            .env("UNCUT_EXTERNAL_IDLE_MS", "200");
        Alone::of(&mut command)
    }
}

#[test]
fn an_agent_that_chose_no_project_works_on_the_one_in_front_in_the_app() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let films = [film(&work, "First"), film(&work, "Second")];
    let window = Arc::new(service(&work.join("app")));
    let client = window.client();
    let open = |film: &Path| {
        let dir = film.display().to_string();
        now(ask::<ProjectOpen>(&client, ProjectAt { dir })).unwrap();
    };
    let door = OutsideDoor::in_folder(&work.join("data"));
    let front = Arc::clone(&window);
    let forward: Forward = Arc::new(move |message| front.answer_outside(message));
    let token = door.token().unwrap();
    let runtime = Runtime::new().unwrap();
    let gateway = runtime.block_on(Gateway::open(0, token, forward)).unwrap();
    let mut command = command(&work, &[]);
    command
        .env("UNCUT_MCP_PORT", gateway.port().to_string())
        .env("UNCUT_EXTERNAL_IDLE_MS", "200");
    let mut agent = Alone::of(&mut command);

    let nothing = agent.call("project_read", json!({}));
    nothing.refused(&["project_open", "Let agents outside Uncut"]);
    door.set_open(true).unwrap();
    let nothing = agent.call("project_read", json!({}));
    nothing.refused(&["project_open"]);
    open(&films[0]);
    agent.title("one", 0);
    open(&films[1]);
    agent.title("two", 0);
    now(ask::<ProjectClose>(&client, Nothing {})).unwrap();
    agent.title("alone", 30);
    assert_eq!(owner(&films[1]), Some(agent.process.id()));
    wait_until("let go", || owner(&films[1]).is_none());
    open(&films[0]);
    agent.title("back", 30);
    assert_eq!(titles_in(&films[0]), ["one", "back"]);
    assert_eq!(titles_in(&films[1]), ["two", "alone"]);
}

#[test]
fn an_agent_takes_back_its_edits_wherever_the_project_was_when_it_made_them() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Moves");
    let app = App::new(&work);
    app.door.set_open(true).unwrap();
    let [mut agent, mut other] = [app.agent(&work), app.agent(&work)];
    agent.call("project_open", json!({ "path": film })).ok();
    agent.title("alone", 0);
    app.open(&film);
    other.title("of-other", 30);
    agent.call("project_undo", json!({})).refused(&["of-other"]);
    other.call("project_undo", json!({})).ok();
    other.call("project_undo", json!({})).refused(&["alone"]);
    agent.title("in-app", 60);
    app.close();
    agent.call("project_undo", json!({})).ok();
    assert_eq!(titles_in(&film), ["alone"]);
}

#[test]
fn a_card_of_a_call_that_was_cancelled_is_withdrawn() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Cards");
    let app = App::new(&work);
    app.door.set_open(true).unwrap();
    app.open(&film);
    let cards = Arc::new(Mutex::new(0));
    let shown = Arc::clone(&cards);
    let _state = subscribe::<AgentSubscribe>(&app.window.client(), Nothing {}, move |state| {
        let agents = state.unwrap().map(|state| state.agents).unwrap_or_default();
        let waiting = agents
            .iter()
            .flatten()
            .filter(|agent| agent.approval.is_some());
        *shown.lock().unwrap() = waiting.count();
    });
    let are_shown = |count: usize| *cards.lock().unwrap() == count;
    let mut agent = app.agent(&work);
    agent.title("stays", 0);
    let delete = |agent: &mut Alone| {
        let base = agent.revision();
        let ops = json!([{ "op": "delete_item", "item": "stays" }]);
        let edit = json!({ "baseRevision": base, "summary": "Delete it", "ops": ops });
        let asked = agent.begin("timeline_edit", edit);
        wait_until("asked", || are_shown(1));
        asked
    };
    let asked = delete(&mut agent);
    agent.cancel(asked);
    wait_until("withdrawn", || are_shown(0));
    delete(&mut agent);
    drop(agent);
    wait_until("withdrawn", || are_shown(0));
    assert_eq!(titles_in(&film), ["stays"]);
}

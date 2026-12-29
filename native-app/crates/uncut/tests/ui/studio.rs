//! A project whose agents are the fake Claude Code and the fake Codex of the TypeScript app.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uncut_store::history::{AgentChange, History};

use crate::app::{App, At, middle};
use crate::real::Place;

const PATIENCE: Duration = Duration::from_secs(20);
const WIDE: &str = "1440x900";
pub const NARROW: &str = "960x640";

pub struct Studio {
    pub place: Place,
    variables: Vec<(String, String)>,
}

/// `UNCUT_STUDIO_SIZE` runs every scenario in a window of another size.
fn size() -> String {
    std::env::var("UNCUT_STUDIO_SIZE").unwrap_or_else(|_| WIDE.into())
}

pub fn helper(name: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/helpers");
    folder.join(name).display().to_string()
}

/// The variables with which an app takes the fakes for the real agents.
pub fn agents_of(place: &Place, plan: &Value) -> Vec<(String, String)> {
    let path = place.path();
    fs::write(path.join("plan.json"), plan.to_string()).unwrap();
    let inside = |name: &str| path.join(name).display().to_string();
    let variables = [
        ("UNCUT_CLAUDE", helper("fake-claude.ts")),
        ("UNCUT_CODEX", helper("fake-codex.ts")),
        ("FAKE_PLAN", inside("plan.json")),
        ("FAKE_PROMPT_LOG", inside("prompts.jsonl")),
        ("FAKE_RESULT_LOG", inside("results.jsonl")),
    ];
    variables
        .map(|(name, value)| (name.to_string(), value))
        .into()
}

/// The middle of the name at the pointer of the first agent.
pub fn pointer(app: &mut App) -> Option<At> {
    app.find("Editor works here").map(|node| middle(&node))
}

impl Studio {
    /// Each part of the plan is what the agent does with one message.
    pub fn new(plan: &Value) -> Self {
        Self::at(Place::new(), plan)
    }

    pub fn at(place: Place, plan: &Value) -> Self {
        Self {
            variables: agents_of(&place, plan),
            place,
        }
    }

    pub fn with(mut self, name: &str, value: &str) -> Self {
        self.variables.retain(|it| it.0 != name);
        self.variables.push((name.to_string(), value.to_string()));
        self
    }

    /// A program of these lines, run by the shell.
    pub fn program(&self, name: &str, lines: &str) -> String {
        let path = self.place.path().join(name);
        fs::write(&path, format!("#!/bin/sh\n{lines}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    }

    pub fn open(&self) -> App {
        self.open_at(&size())
    }

    pub fn open_at(&self, size: &str) -> App {
        let film = self.place.film();
        self.start(&[film.to_str().unwrap(), "--size", size])
    }

    pub fn welcome(&self) -> App {
        self.start(&["--size", &size()])
    }

    fn start(&self, arguments: &[&str]) -> App {
        let data = self.place.data().display().to_string();
        let variables = self.variables.iter();
        let variables: Vec<_> = variables
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        App::start_with(&[arguments, &["--data", &data]].concat(), &variables)
    }

    /// What the fakes wrote down, one value for each line.
    fn log(&self, name: &str) -> Vec<Value> {
        let text = fs::read_to_string(self.place.path().join(name)).unwrap_or_default();
        let lines = text.lines().map(serde_json::from_str);
        lines.map(Result::unwrap).collect()
    }

    pub fn prompts(&self) -> Vec<Value> {
        self.log("prompts.jsonl")
    }

    pub fn results(&self) -> Vec<Value> {
        self.log("results.jsonl")
    }

    pub fn keep(&self, change: &AgentChange) {
        History::open(&self.place.film())
            .save_agent(change)
            .unwrap();
    }

    /// What the agent was told is the best witness of a scenario that failed.
    fn tell(&self) {
        for result in self.results() {
            let shown: String = result.to_string().chars().take(600).collect();
            println!("told: {shown}");
        }
    }

    pub fn film(&self) -> String {
        fs::read_to_string(self.place.film().join("project.json")).unwrap()
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.tell();
        }
    }
}

pub fn title(name: &str, start: u32) -> Value {
    json!({ "op": "insert_item", "track": "text", "item": {
        "id": name.to_lowercase(), "type": "text", "start": start, "duration": 60, "text": name,
        "style": { "preset": "text.title" },
    } })
}

pub fn edit(summary: &str, ops: &[Value]) -> Value {
    json!({ "tool": "timeline_edit", "args": {
        "baseRevision": "$rev", "summary": summary, "ops": ops,
    } })
}

pub fn read() -> Value {
    json!({ "tool": "project_read", "args": {} })
}

/// Waits for something of the agents, without waiting until the window is at rest.
pub fn until(app: &mut App, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    let start = Instant::now();
    loop {
        let state = app.state_now();
        if holds(&state) {
            return state;
        }
        let chat = &state["chat"];
        assert!(start.elapsed() < PATIENCE, "{what} never came: {chat}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn ready(app: &mut App) {
    until(app, "an agent", |state| state["chat"]["agent"].is_string());
}

pub fn field(app: &mut App) -> At {
    middle(&app.find_role("AXTextArea", "Message to the agent"))
}

pub fn draft(app: &mut App) -> Value {
    app.find_role("AXTextArea", "Message to the agent")["value"].clone()
}

pub fn say(app: &mut App, text: &str) {
    let at = field(app);
    app.click(at);
    app.write(text);
    app.key("return");
}

pub fn is_idle(state: &Value) -> bool {
    state["chat"]["status"] == "Idle"
}

pub fn asks(state: &Value) -> bool {
    state["chat"]["requests"][0].is_string()
}

pub fn turns(state: &Value) -> &Vec<Value> {
    state["chat"]["turns"].as_array().expect("a chat")
}

pub fn last(state: &Value) -> &Value {
    turns(state).last().unwrap_or(&Value::Null)
}

/// The fake ends each answer with a count of its steps.
pub fn answered(state: &Value, words: &str) -> bool {
    let text = last(state)["text"].as_str().unwrap_or_default();
    text.split("\nDone: ").next() == Some(words)
}

/// Scrolls the page until the control is inside the window.
pub fn reach(app: &mut App, name: &str, bottom: f64) {
    let page = At(460.0, 300.0);
    for _ in 0..30 {
        if app.place(name).1 < bottom {
            return;
        }
        app.scroll(page, -80);
    }
    panic!("{name} stays below {bottom}");
}

/// Scrolls what lies under that place until the control isn't below the edge any more.
pub fn into_sight(app: &mut App, name: &str, over: At, edge: f64) {
    for _ in 0..30 {
        if app.place(name).1 <= edge {
            return;
        }
        app.scroll(over, -30);
    }
    panic!("{name} stays below {edge}");
}

pub fn timeline_top(app: &mut App) -> f64 {
    app.find_role("AXGroup", "Timeline")["y"].as_f64().unwrap()
}

/// Whether that many turns are over.
pub fn are_over(count: usize) -> impl Fn(&Value) -> bool {
    move |state| {
        let turns = state["chat"]["turns"].as_array();
        turns.is_some_and(|turns| turns.len() == count)
            && is_idle(state)
            && last(state)["status"] != "Running"
    }
}

pub fn failed(state: &Value) -> bool {
    let turns = state["chat"]["turns"].as_array();
    let last = turns.and_then(|turns| turns.last());
    last.is_some_and(|turn| turn["status"].as_str().unwrap().starts_with("Failed"))
}

pub fn choose(app: &mut App, button: &str, choice: &str) {
    let at = named(app, button);
    app.click(at);
    app.press(choice);
}

/// The middle of the first control whose name begins with that.
pub fn named(app: &mut App, start: &str) -> At {
    let is_it = |node: &Value| {
        let name = node["name"].as_str();
        name.is_some_and(|name| name.starts_with(start))
    };
    let node = app.tree().into_iter().find(is_it);
    middle(&node.unwrap_or_else(|| panic!("nothing begins with {start:?}")))
}

/// Nothing is drawn and nothing is wanted for so long, once no caret blinks any more.
pub fn rests(app: &mut App) {
    app.wait();
    app.tell(json!({ "do": "leaveField" }));
    app.wait();
    app.rests(3.0);
}

pub fn path_text(path: &Path) -> String {
    path.display().to_string()
}

pub fn is_file(path: &Path) -> bool {
    path.is_file()
}

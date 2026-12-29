//! A film whose agent is the fake Claude Code of the TypeScript app.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use uncut_server::Options;

use super::{Connection, Server};

pub fn helpers() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/helpers")
}

/// A film with the first agent, whose turns the fake plays from a plan.
pub struct Talk {
    pub server: Server,
    pub client: Connection,
    pub states: u64,
    pub film: PathBuf,
}

impl Talk {
    /// `<scratch>` in the plan is the folder that the film lies in.
    pub fn new(plan: &Value, variables: &[(&str, &str)]) -> Self {
        Self::with(plan, variables, |options| options)
    }

    pub fn with(
        plan: &Value,
        variables: &[(&str, &str)],
        change: impl FnOnce(Options) -> Options,
    ) -> Self {
        let server = Server::start_with(|folder, mut options| {
            let here = folder.canonicalize().unwrap();
            let plan = plan.to_string();
            let plan = plan.replace("<scratch>", &here.display().to_string());
            fs::write(folder.join("plan.json"), plan).unwrap();
            let claude = helpers().join("fake-claude.ts");
            let given = &mut options.agent_variables;
            given.set("UNCUT_CLAUDE", claude);
            given.set("FAKE_PLAN", folder.join("plan.json"));
            given.set("FAKE_PROMPT_LOG", folder.join("prompts.jsonl"));
            given.set("FAKE_RESULT_LOG", folder.join("results.jsonl"));
            variables
                .iter()
                .for_each(|(name, value)| given.set(name, value));
            change(options)
        });
        let mut client = server.connect();
        let film = server.film(&mut client);
        let states = client.request("agent.subscribe", json!({}));
        let mut talk = Self {
            server,
            client,
            states,
            film,
        };
        talk.state(|state| state["agents"][0]["status"] == "idle");
        talk
    }

    pub fn state(&mut self, is_wanted: impl Fn(&Value) -> bool) -> Value {
        self.client.event_where(self.states, is_wanted)
    }

    pub fn send(&mut self, prompt: &str) -> String {
        let sent = self.client.ok("agent.send", json!({ "prompt": prompt }));
        sent["turnId"].as_str().expect("a turn").to_string()
    }

    pub fn queue(&mut self, prompt: &str) -> Value {
        self.client
            .ok("agent.send", json!({ "prompt": prompt, "queue": true }))
    }

    /// Waits as long as something of the turn changes.
    pub fn over(&mut self, turn: &str) -> Value {
        let mut last = None;
        loop {
            let state = self.state(|state| turn_of(state, turn) != last.as_ref());
            let now = turn_of(&state, turn).cloned();
            match now {
                Some(turn) if turn["status"] != "running" => return turn,
                now => last = now,
            }
        }
    }

    pub fn lines(&self, name: &str) -> Vec<Value> {
        let text = fs::read_to_string(self.server.folder.path().join(name)).unwrap_or_default();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// Sends a message and answers every card until the turn is over.
    pub fn turn(&mut self, message: &Value, allow: bool) -> Value {
        let sent = self.client.ok("agent.send", message.clone());
        let turn = sent["turnId"].as_str().expect("a turn").to_string();
        let is_over =
            |state: &Value| turn_of(state, &turn).is_some_and(|turn| turn["status"] != "running");
        let mut answered = Vec::new();
        loop {
            let state = self.state(|state| {
                let card = &state["agents"][0]["approval"]["id"];
                is_over(state) || (card.is_string() && !answered.contains(card))
            });
            if is_over(&state) {
                return turn_of(&state, &turn).unwrap().clone();
            }
            let card = state["agents"][0]["approval"]["id"].clone();
            let answer = json!({ "id": card, "allow": allow });
            self.client.ok("agent.approve", answer);
            answered.push(card);
        }
    }

    /// The steps that a turn awaits under this name.
    pub fn play(&self, name: &str, steps: &Value) {
        play_at(&self.server.folder.path().join(name), steps);
    }

    /// What the tools answered so far.
    pub fn answers(&self) -> Vec<Answered> {
        let lines = self.lines("results.jsonl").into_iter();
        lines.map(Answered::of).collect()
    }

    pub fn prompts(&self) -> Vec<Value> {
        self.lines("prompts.jsonl")
    }
}

/// The fake reads the file as soon as it is there, so it has to be whole then.
fn play_at(path: &Path, steps: &Value) {
    let aside = path.with_extension("part");
    fs::write(&aside, steps.to_string()).unwrap();
    fs::rename(aside, path).unwrap();
}

/// What a tool answered.
#[derive(Debug)]
pub struct Answered {
    pub tool: String,
    pub is_refused: bool,
    pub text: String,
    pub pictures: Vec<Vec<u8>>,
}

impl Answered {
    fn of(line: Value) -> Self {
        let parts = line["result"]["content"].as_array().unwrap();
        let texts = parts.iter().filter_map(|part| part["text"].as_str());
        let pictures = parts.iter().filter_map(|part| part["data"].as_str());
        Self {
            tool: line["tool"].as_str().unwrap().to_string(),
            is_refused: line["result"]["isError"] == true,
            text: texts.collect(),
            pictures: pictures
                .map(|data| STANDARD.decode(data).unwrap())
                .collect(),
        }
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|_| panic!("no JSON: {}", self.text))
    }

    #[track_caller]
    pub fn expect_ok(&self) -> &Self {
        assert!(!self.is_refused, "{}: {}", self.tool, self.text);
        self
    }

    #[track_caller]
    pub fn expect_refused(&self, words: &str) -> &Self {
        assert!(self.is_refused, "{} went through: {}", self.tool, self.text);
        assert!(self.text.contains(words), "{}: {}", self.tool, self.text);
        self
    }
}

pub fn call(tool: &str, args: Value) -> Value {
    json!({ "tool": tool, "args": args })
}

pub fn turn_of<'a>(state: &'a Value, id: &str) -> Option<&'a Value> {
    state["turns"]
        .as_array()?
        .iter()
        .find(|turn| turn["id"] == id)
}

pub fn edit(ops: &[Value], summary: &str) -> Value {
    json!({ "tool": "timeline_edit", "args": { "baseRevision": "$rev", "summary": summary, "ops": ops } })
}

pub fn read() -> Value {
    json!({ "tool": "project_read", "args": {} })
}

//! `uncut-server mcp` as Claude Code or Codex runs it: a program on stdin and stdout.
#![allow(dead_code)]

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uncut_server::modules;
use uncut_store::{NewProject, Projects, Recents};

use super::insert_title;

pub const PROGRAM: &str = env!("CARGO_BIN_EXE_uncut-server");
const PATIENCE: Duration = Duration::from_secs(60);

/// A project that no program has open.
pub fn film(folder: &Path, name: &str) -> PathBuf {
    let modules = Arc::new(modules(None).unwrap());
    let projects = Projects::new(modules, Recents::in_folder(&folder.join("maker")));
    let made = projects.create(&NewProject::new(folder, name)).unwrap();
    made.folder().to_path_buf()
}

/// The home folder has a Movies folder, for new projects and exports.
pub fn command(folder: &Path, arguments: &[&str]) -> Command {
    fs::create_dir_all(folder.join("home/Movies")).unwrap();
    let mut command = Command::new(PROGRAM);
    command
        .arg("mcp")
        .arg("--data-dir")
        .arg(folder.join("data"))
        .args(arguments)
        .env("UNCUT_SHELL_ENV", "off")
        .env("UNCUT_KEYS", "memory")
        .env("HOME", folder.join("home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

pub struct Alone {
    pub process: Child,
    input: Option<ChildStdin>,
    answers: Receiver<Value>,
    early: HashMap<u64, Value>,
    last_id: u64,
}

#[derive(Debug)]
pub struct Said {
    pub text: String,
    pub has_failed: bool,
}

impl Said {
    #[track_caller]
    pub fn ok(self) -> Self {
        assert!(!self.has_failed, "{}", self.text);
        self
    }

    /// Every one of the words is in the refusal.
    #[track_caller]
    pub fn refused(self, words: &[&str]) -> Self {
        assert!(self.has_failed, "went through: {}", self.text);
        for word in words {
            assert!(self.text.contains(word), "no {word:?} in {}", self.text);
        }
        self
    }

    pub fn json(&self) -> Value {
        let text = self.text.lines().next().unwrap_or_default();
        serde_json::from_str(text).unwrap_or_else(|_| panic!("no JSON: {}", self.text))
    }
}

impl Alone {
    pub fn start(folder: &Path, arguments: &[&str]) -> Self {
        Self::of(&mut command(folder, arguments))
    }

    pub fn of(command: &mut Command) -> Self {
        let mut process = command.spawn().unwrap();
        let (tell, answers) = channel();
        let output = BufReader::new(process.stdout.take().unwrap());
        thread::spawn(move || {
            for line in output.lines() {
                let line = line.unwrap();
                let answer = serde_json::from_str::<Value>(&line);
                let answer = answer.unwrap_or_else(|_| json!({ "stray": line }));
                if tell.send(answer).is_err() {
                    return;
                }
            }
        });
        Self {
            input: process.stdin.take(),
            process,
            answers,
            early: HashMap::new(),
            last_id: 0,
        }
    }

    pub fn write(&mut self, line: &str) {
        let input = self.input.as_mut().unwrap();
        input.write_all(line.as_bytes()).unwrap();
        input.write_all(b"\n").unwrap();
        input.flush().unwrap();
    }

    pub fn send(&mut self, method: &str, params: Value) -> u64 {
        self.last_id += 1;
        let id = self.last_id;
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.write(&message.to_string());
        id
    }

    /// Anything on stdout that isn't an answer of the protocol fails the test.
    #[track_caller]
    pub fn answer(&mut self, id: u64) -> Value {
        loop {
            if let Some(answer) = self.early.remove(&id) {
                return answer;
            }
            let answer = self.answers.recv_timeout(PATIENCE).expect("an answer");
            assert_eq!(answer["jsonrpc"], "2.0", "{answer}");
            self.early
                .insert(answer["id"].as_u64().unwrap_or_default(), answer);
        }
    }

    #[track_caller]
    pub fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        self.answer(id)
    }

    pub fn tools(&mut self) -> Vec<String> {
        let listed = self.ask("tools/list", json!({}));
        let tools = listed["result"]["tools"].as_array().unwrap().iter();
        let names = tools.filter_map(|tool| tool["name"].as_str());
        names.map(str::to_string).collect()
    }

    pub fn begin(&mut self, tool: &str, arguments: Value) -> u64 {
        self.send(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        )
    }

    pub fn cancel(&mut self, id: u64) {
        let params = json!({ "requestId": id });
        let told =
            json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": params });
        self.write(&told.to_string());
    }

    /// Whether an answer came while another one was waited for.
    pub fn is_answered(&self, id: u64) -> bool {
        self.early.contains_key(&id)
    }

    #[track_caller]
    pub fn said(&mut self, id: u64) -> Said {
        let answer = self.answer(id);
        let result = &answer["result"];
        let parts = result["content"].as_array();
        let parts = parts
            .unwrap_or_else(|| panic!("no content: {answer}"))
            .iter();
        let texts: Vec<_> = parts.filter_map(|part| part["text"].as_str()).collect();
        Said {
            text: texts.join("\n"),
            has_failed: result["isError"] == true,
        }
    }

    #[track_caller]
    pub fn call(&mut self, tool: &str, arguments: Value) -> Said {
        let id = self.begin(tool, arguments);
        self.said(id)
    }

    #[track_caller]
    pub fn revision(&mut self) -> Value {
        self.call("project_read", json!({})).ok().json()["revision"].clone()
    }

    #[track_caller]
    pub fn edit(&mut self, base: &Value, ops: &[Value], summary: &str) -> Said {
        let asked = json!({ "baseRevision": base, "summary": summary, "ops": ops });
        self.call("timeline_edit", asked)
    }

    /// Reads the project and puts a title into it.
    #[track_caller]
    pub fn title(&mut self, id: &str, start: u32) {
        let base = self.revision();
        self.edit(&base, &[insert_title(id, start)], &format!("Title {id}"))
            .ok();
    }

    /// The client goes away.
    pub fn hang_up(&mut self) {
        self.input = None;
    }

    /// Waits for the end of the program and gives what it wrote to stderr.
    #[track_caller]
    pub fn end(&mut self, patience: Duration) -> String {
        let since = Instant::now();
        while self.process.try_wait().unwrap().is_none() {
            assert!(since.elapsed() < patience, "it still runs");
            thread::sleep(Duration::from_millis(10));
        }
        let mut errors = String::new();
        let stderr = self.process.stderr.as_mut().unwrap();
        stderr.read_to_string(&mut errors).unwrap();
        errors
    }
}

impl Drop for Alone {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

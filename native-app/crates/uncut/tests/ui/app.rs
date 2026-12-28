//! The built app, driven over its socket.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use image::RgbaImage;
use serde_json::{Value, json};

use crate::times::Times;

/// Each app is a process of its own that never takes the focus, so several run side by side. More
/// than these only wait for each other's processor time.
const SIDE_BY_SIDE: usize = 6;

static FREE: Mutex<usize> = Mutex::new(SIDE_BY_SIDE);
static SOME_ARE_FREE: Condvar = Condvar::new();

struct Places(usize);

impl Places {
    fn take(count: usize) -> Self {
        let free = FREE.lock().unwrap_or_else(PoisonError::into_inner);
        let enough = SOME_ARE_FREE.wait_while(free, |free| *free < count);
        *enough.unwrap_or_else(PoisonError::into_inner) -= count;
        Self(count)
    }
}

impl Drop for Places {
    fn drop(&mut self) {
        *FREE.lock().unwrap_or_else(PoisonError::into_inner) += self.0;
        SOME_ARE_FREE.notify_all();
    }
}

const OF_THE_PERSON: [&str; 8] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "ELEVENLABS_API_KEY",
];

const NOTHING_THERE: [(&str, &str); 5] = [
    ("UNCUT_DRAWN_CAPTURE", "allowed"),
    ("UNCUT_KEYS", "memory"),
    ("UNCUT_SHELL_ENV", "off"),
    ("UNCUT_CLAUDE", "/nowhere/claude"),
    ("UNCUT_CODEX", "/nowhere/codex"),
];

const SETTLES_IN: Duration = Duration::from_secs(12);
/// Long enough for a busy Mac. A scenario that goes well never waits for it.
const PATIENCE: Duration = Duration::from_secs(30);
/// How often a scenario looks for what happens outside the window.
const LOOK: Duration = Duration::from_millis(5);

pub struct App {
    child: Child,
    orders: UnixStream,
    answers: BufReader<UnixStream>,
    folder: tempfile::TempDir,
    times: Times,
    _places: Places,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At(pub f64, pub f64);

fn pointer(kind: &str, at: At, clicks: usize, keys: &str) -> Value {
    let (_, held) = physical(&format!("{keys}+a"));
    json!({ "do": "pointer", "kind": kind, "x": at.0, "y": at.1, "clicks": clicks, "held": held })
}

/// "cmd+shift+z", with the names of a US keyboard for the physical keys.
fn physical(stroke: &str) -> (u16, Value) {
    let mut parts: Vec<&str> = stroke.split('+').collect();
    let key = parts.pop().unwrap_or_default();
    let code = match key {
        "a" => 0,
        "s" => 1,
        "d" => 2,
        "h" => 4,
        "z" => 6,
        "x" => 7,
        "b" => 11,
        "c" => 8,
        "i" => 34,
        "o" => 31,
        "l" => 37,
        "j" => 38,
        "k" => 40,
        "n" => 45,
        "e" => 14,
        "w" => 13,
        "v" => 9,
        "y" => 16,
        "f" => 3,
        "f10" => 109,
        "t" => 17,
        "0" => 29,
        "1" => 18,
        "2" => 19,
        "3" => 20,
        "4" => 21,
        "7" => 26,
        "=" => 24,
        "[" => 33,
        "]" => 30,
        "-" => 27,
        "," => 43,
        "/" => 44,
        "r" => 15,
        "q" => 12,
        "return" => 36,
        "tab" => 48,
        "space" => 49,
        "delete" => 51,
        "escape" => 53,
        "home" => 115,
        "end" => 119,
        "left" => 123,
        "right" => 124,
        "down" => 125,
        "up" => 126,
        _ => panic!("no key {key}"),
    };
    let holds = |name: &str| parts.contains(&name);
    let held = json!({
        "command": holds("cmd"), "shift": holds("shift"),
        "option": holds("alt"), "control": holds("ctrl"),
    });
    (code, held)
}

/// The app that was built with the tests, or another build of it that `UNCUT_APP` names.
fn program() -> PathBuf {
    let other = std::env::var_os("UNCUT_APP");
    other.map_or_else(|| env!("CARGO_BIN_EXE_uncut").into(), PathBuf::from)
}

impl App {
    pub fn film() -> Self {
        Self::start(&["--sample", "film"])
    }

    pub fn start(arguments: &[&str]) -> Self {
        Self::start_with(arguments, &[])
    }

    /// With no other app of this run beside it, to measure what it costs.
    pub fn start_alone(arguments: &[&str]) -> Self {
        Self::start_in(Places::take(SIDE_BY_SIDE), arguments, &[]).at_rest()
    }

    /// The app sees no program, key or setting of the person at this computer but what is given.
    pub fn start_with(arguments: &[&str], variables: &[(&str, &str)]) -> Self {
        Self::start_in(Places::take(1), arguments, variables).at_rest()
    }

    /// With what it reads at its start still on its way.
    pub fn start_now(arguments: &[&str]) -> Self {
        Self::start_in(Places::take(1), arguments, &[])
    }

    fn at_rest(mut self) -> Self {
        self.wait();
        self.times.has_started();
        self
    }

    fn start_in(places: Places, arguments: &[&str], variables: &[(&str, &str)]) -> Self {
        let times = Times::new();
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("Movies")).unwrap();
        let socket = folder.path().join("driver");
        let mut command = Command::new(program());
        for name in OF_THE_PERSON {
            command.env_remove(name);
        }
        let mut child = command
            .args(arguments)
            .arg("--driver")
            .arg(&socket)
            .env("HOME", folder.path())
            .envs(NOTHING_THERE)
            .envs(variables.iter().copied())
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        let orders = loop {
            match UnixStream::connect(&socket) {
                Ok(stream) => break stream,
                Err(error) => assert!(start.elapsed() < Duration::from_secs(20), "{error}"),
            }
            assert!(child.try_wait().unwrap().is_none(), "the app ended");
            std::thread::sleep(LOOK);
        };
        let answers = BufReader::new(orders.try_clone().unwrap());
        let mut app = Self {
            child,
            orders,
            answers,
            folder,
            times,
            _places: places,
        };
        app.move_things(false);
        app
    }

    /// Panels, sheets and toasts are at their end at once unless a scenario wants to see them move.
    pub fn move_things(&mut self, on: bool) {
        self.tell(json!({ "do": "motion", "on": on }));
    }

    pub fn ask(&mut self, order: Value) -> Result<Value, String> {
        let asked = Instant::now();
        writeln!(self.orders, "{order}").unwrap();
        let mut line = String::new();
        self.answers.read_line(&mut line).unwrap();
        let name = order["do"].as_str().unwrap_or_default();
        self.times.add(name, asked.elapsed());
        if line.is_empty() {
            return Err("the app has quit".into());
        }
        let mut answer: Value = serde_json::from_str(&line).unwrap();
        match answer.get("error") {
            Some(error) => Err(error.to_string()),
            None => Ok(answer["ok"].take()),
        }
    }

    pub fn tell(&mut self, order: Value) -> Value {
        let shown = order.to_string();
        self.ask(order)
            .unwrap_or_else(|error| panic!("{shown}: {error}"))
    }

    pub fn wait(&mut self) {
        self.tell(json!({ "do": "waitIdle" }));
    }

    /// The state with things still on their way.
    pub fn state_now(&mut self) -> Value {
        self.tell(json!({ "do": "state" }))
    }

    pub fn state(&mut self) -> Value {
        self.wait();
        self.tell(json!({ "do": "state" }))
    }

    pub fn number(&mut self, field: &str) -> f64 {
        let state = self.state();
        state[field]
            .as_f64()
            .unwrap_or_else(|| panic!("{field} is {}", state[field]))
    }

    /// A number of the state by its path, as "/project/revision".
    pub fn number_in(&mut self, path: &str) -> f64 {
        let state = self.state();
        let found = state.pointer(path).and_then(Value::as_f64);
        found.unwrap_or_else(|| panic!("no number at {path}"))
    }

    pub fn key(&mut self, stroke: &str) {
        let (code, held) = physical(stroke);
        self.tell(json!({ "do": "key", "code": code, "held": held }));
    }

    pub fn write(&mut self, text: &str) {
        self.tell(json!({ "do": "type", "text": text }));
    }

    pub fn pointer(&mut self, kind: &str, at: At, clicks: usize, keys: &str) {
        self.tell(pointer(kind, at, clicks, keys));
    }

    pub fn click(&mut self, at: At) {
        self.click_with(at, "");
    }

    pub fn click_with(&mut self, at: At, keys: &str) {
        self.pointer("move", at, 0, keys);
        self.pointer("down", at, 1, keys);
        self.pointer("up", at, 1, keys);
    }

    pub fn double_click(&mut self, at: At) {
        self.click(at);
        self.pointer("down", at, 2, "");
        self.pointer("up", at, 2, "");
    }

    pub fn right_click(&mut self, at: At) {
        self.pointer("move", at, 0, "");
        self.pointer("rightDown", at, 1, "");
        self.pointer("rightUp", at, 1, "");
    }

    /// Presses, moves in steps and stays down.
    pub fn pull(&mut self, from: At, to: At, keys: &str) {
        self.pointer("move", from, 0, keys);
        self.pointer("down", from, 1, keys);
        for step in 1..=5 {
            let part = f64::from(step) / 5.0;
            let at = At(
                from.0 + (to.0 - from.0) * part,
                from.1 + (to.1 - from.1) * part,
            );
            self.pointer("drag", at, 1, keys);
        }
    }

    pub fn drag(&mut self, from: At, to: At, keys: &str) {
        self.pull(from, to, keys);
        self.pointer("up", to, 1, keys);
    }

    pub fn tree(&mut self) -> Vec<Value> {
        self.wait();
        self.tree_now()
    }

    /// The tree with things still on their way.
    pub fn tree_now(&mut self) -> Vec<Value> {
        let tree = self.tell(json!({ "do": "tree" }));
        tree.as_array().cloned().unwrap_or_default()
    }

    pub fn find(&mut self, name: &str) -> Option<Value> {
        self.tree().into_iter().find(|node| node["name"] == name)
    }

    /// The control with this role and name.
    pub fn find_role(&mut self, role: &str, name: &str) -> Value {
        let named = |node: &Value| node["role"] == role && node["name"] == name;
        let tree = self.tree();
        let found = tree.iter().find(|node| named(node)).cloned();
        found.unwrap_or_else(|| panic!("no {role} is called {name:?}"))
    }

    /// Goes on with Tab until a control has the focus.
    pub fn focus(&mut self, role: &str, name: &str) {
        for _ in 0..200 {
            let has_it = |node: &Value| {
                node["focused"] == true && node["role"] == role && node["name"] == name
            };
            if self.tree().iter().any(has_it) {
                return;
            }
            self.key("tab");
        }
        panic!("Tab never reached {name}");
    }

    /// Waits for something that happens off the main thread.
    pub fn until(&mut self, what: &str, mut is_so: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        while !is_so(self) {
            if start.elapsed() > PATIENCE {
                let state = self.state_now();
                let (toast, notes) = (&state["toast"], &state["notes"]);
                let words = &state["words"];
                panic!("never {what}; the window says {toast}, notes {notes}, words {words}");
            }
            std::thread::sleep(LOOK);
        }
    }

    /// Whether a control says these words in its name.
    pub fn says(&mut self, words: &str) -> bool {
        self.wait();
        self.says_now(words)
    }

    pub fn says_now(&mut self, words: &str) -> bool {
        let tree = self.tree_now();
        tree.iter()
            .any(|node| node["name"].as_str().is_some_and(|it| it.contains(words)))
    }

    /// The middle of the control with this name.
    pub fn place(&mut self, name: &str) -> At {
        let Some(node) = self.find(name) else {
            let names = self.tree();
            let names: Vec<&str> = names
                .iter()
                .filter_map(|node| node["name"].as_str())
                .collect();
            panic!("nothing is called {name:?} among {names:?}");
        };
        middle(&node)
    }

    pub fn press(&mut self, name: &str) {
        let at = self.place(name);
        self.click(at);
    }

    /// Where a frame of a lane is in the window. Lanes go by their number, as "V1". All of the project
    /// is shown first when the frame is out of sight.
    pub fn on_lane(&mut self, number: &str, frame: f64) -> At {
        let state = self.state();
        let read = |field: &str| state[field].as_f64().unwrap();
        let across = frame * read("perFrame") - read("scroll");
        let width = state["lanesAt"][2].as_f64().unwrap();
        if !(0.0..=width).contains(&across) {
            self.press("Fit the project");
        }
        self.place_on_lane(number, frame)
    }

    fn place_on_lane(&mut self, number: &str, frame: f64) -> At {
        let state = self.state();
        let lanes = state["lanes"].as_array().unwrap();
        let index = lanes
            .iter()
            .position(|lane| lane["number"] == number)
            .unwrap_or_else(|| panic!("no lane {number}"));
        let row = &state["lanesTop"][index];
        let (top, height) = (row[0].as_f64().unwrap(), row[1].as_f64().unwrap());
        let area = &state["lanesAt"];
        let x = frame * state["perFrame"].as_f64().unwrap() - state["scroll"].as_f64().unwrap();
        let down = state["scrollDown"].as_f64().unwrap();
        At(
            area[0].as_f64().unwrap() + x,
            area[1].as_f64().unwrap() + top - down + height * 0.6,
        )
    }

    /// Takes the picture and the sound of a clip apart.
    pub fn unlink(&mut self, number: &str, frame: f64) {
        let at = self.on_lane(number, frame);
        self.right_click(at);
        self.press("Unlink");
    }

    /// Where a frame of an open lane of keys is, at a part of its height from the top.
    pub fn on_curve(&mut self, name: &str, frame: f64, part: f64) -> At {
        let state = self.state();
        let curves = state["curves"].as_array().unwrap();
        let curve = curves.iter().find(|it| it["name"] == name);
        let curve = curve.unwrap_or_else(|| panic!("no lane of {name} among {curves:?}"));
        let read = |value: &Value| value.as_f64().unwrap();
        let across = frame * read(&state["perFrame"]) - read(&state["scroll"]);
        let down = read(&curve["at"][0]) + read(&curve["at"][1]) * part;
        At(
            read(&state["lanesAt"][0]) + across,
            read(&state["lanesAt"][1]) + down - read(&state["scrollDown"]),
        )
    }

    /// Start and length of an item.
    pub fn clip(&mut self, id: &str) -> Option<(f64, f64)> {
        let state = self.state();
        let lanes = state["lanes"].as_array()?.clone();
        let mut clips = lanes
            .iter()
            .flat_map(|lane| lane["clips"].as_array().cloned().unwrap_or_default());
        let clip = clips.find(|clip| clip["id"] == id)?;
        Some((clip["start"].as_f64()?, clip["duration"].as_f64()?))
    }

    pub fn selected(&mut self) -> Vec<String> {
        let state = self.state();
        let ids = state["selected"].as_array().cloned().unwrap_or_default();
        ids.iter()
            .filter_map(|id| id.as_str().map(str::to_string))
            .collect()
    }

    /// Saves a picture of the window when `UNCUT_PICTURES` names a folder.
    pub fn picture(&mut self, name: &str) {
        self.save_picture(name, false);
    }

    /// The same with things still on their way.
    pub fn picture_now(&mut self, name: &str) {
        self.save_picture(name, true);
    }

    fn save_picture(&mut self, name: &str, now: bool) {
        let Some(folder) = std::env::var_os("UNCUT_PICTURES").map(PathBuf::from) else {
            return;
        };
        let path = folder.join(format!("{name}.png"));
        self.tell(json!({ "do": "screenshot", "path": path, "now": now }));
    }

    /// What the window shows, one point to a pixel or more.
    pub fn pixels(&mut self) -> RgbaImage {
        let path = self.folder.path().join("window.png");
        self.tell(json!({ "do": "screenshot", "path": path }));
        let bytes = std::fs::read(path).unwrap();
        let picture = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png);
        picture.unwrap().into_rgba8()
    }

    /// Scrolls the panel under a point.
    pub fn scroll(&mut self, at: At, down: i32) {
        self.scroll_with(at, down, "");
    }

    pub fn scroll_with(&mut self, at: At, down: i32, keys: &str) {
        let (_, held) = physical(&format!("{keys}+a"));
        self.tell(json!({
            "do": "scroll", "x": at.0, "y": at.1, "down": down, "held": held,
        }));
        self.wait();
    }

    /// Nothing is drawn and nothing is wanted for so long. A hint, a toast or a scrollbar may end
    /// before that.
    pub fn rests(&mut self, seconds: f64) -> Value {
        let start = Instant::now();
        loop {
            let rest = self.tell(json!({ "do": "rest", "seconds": seconds }));
            if rest["before"] == rest["after"] && rest["seconds_with_a_wanted_frame"] == 0 {
                return rest;
            }
            assert!(start.elapsed() < SETTLES_IN, "it goes on drawing: {rest}");
        }
    }

    pub fn home(&self) -> &std::path::Path {
        self.folder.path()
    }

    /// Quits as from the menu. False when it ended badly.
    pub fn quit(mut self) -> bool {
        self.ask(json!({ "do": "quit" })).ok();
        self.has_quit()
    }

    pub fn keeps_the_display_on(&self) -> bool {
        let mut pmset = Command::new("pmset");
        let listed = pmset.args(["-g", "assertions"]).output().unwrap().stdout;
        let ours = format!("pid {}(", self.child.id());
        let is_ours = |line: &str| line.contains(&ours) && line.contains("UserIdleDisplaySleep");
        String::from_utf8_lossy(&listed).lines().any(is_ours)
    }

    /// As its menu in the Dock and a logout ask for it.
    pub fn ask_to_quit_from_outside(&self) {
        let process = self.child.id();
        let script = format!(
            "ObjC.import('AppKit'); \
             $.NSRunningApplication.runningApplicationWithProcessIdentifier({process}).terminate"
        );
        let mut asking = Command::new("/usr/bin/osascript");
        asking.args(["-l", "JavaScript", "-e", &script]);
        let answer = asking.output().unwrap();
        assert_eq!(String::from_utf8_lossy(&answer.stdout).trim(), "true");
    }

    /// For a button that ends the app, maybe before it can answer.
    pub fn press_and_quit(mut self, name: &str) -> bool {
        let at = self.place(name);
        self.pointer("move", at, 0, "");
        self.pointer("down", at, 1, "");
        self.ask(pointer("up", at, 1, "")).ok();
        self.has_quit()
    }

    /// Waits for the end. False when it ended badly.
    pub fn has_quit(mut self) -> bool {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.success();
            }
            assert!(start.elapsed() < Duration::from_secs(10), "it never quit");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn kill(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        self.tell(json!({ "do": "resize", "width": width, "height": height }));
    }
}

pub fn middle(node: &Value) -> At {
    let part = |name: &str| node[name].as_f64().unwrap();
    At(
        part("x") + part("width") / 2.0,
        part("y") + part("height") / 2.0,
    )
}

impl Drop for App {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

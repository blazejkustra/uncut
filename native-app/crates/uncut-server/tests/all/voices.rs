//! The offline voice, with a model of a few numbers in the place of the real one.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};
use uncut_server::Options;
use uncut_voice::serve_tiny_model;

use crate::support::talk::{Talk, call};
use crate::support::{Connection, Server};

const SAYS: &str = "This is how I talk.";
const VOICEOVER: &str = "generate.reverb.voiceover";

fn with_a_tiny_model(options: Options, pause: Duration) -> Options {
    Options {
        voice_model_address: Some(serve_tiny_model(pause).unwrap()),
        ..options
    }
}

fn hum(folder: &Path) -> PathBuf {
    let file = folder.join("me.wav");
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "sine=220:duration=6"])
        .arg(&file)
        .status();
    assert!(made.unwrap().success());
    file
}

struct Booth {
    server: Server,
    client: Connection,
    states: u64,
}

impl Booth {
    fn new(pause: Duration) -> Self {
        let server = Server::start_with(|_, options| with_a_tiny_model(options, pause));
        let mut client = server.connect();
        let states = client.request("voices.state", json!({}));
        Self {
            server,
            client,
            states,
        }
    }

    fn asked(&self) -> Value {
        let path = hum(&self.server.work());
        json!({ "path": path, "seconds": 4, "name": "Me", "transcript": SAYS, "consent": true })
    }

    fn clone_in(&mut self, phase: &str) -> Value {
        let is_it = |state: &Value| state["clone"]["phase"] == phase;
        self.client.event_where(self.states, is_it)["clone"].take()
    }
}

fn cloned(state: &Value) -> usize {
    let voices = state["voices"].as_array().unwrap().iter();
    voices.filter(|voice| voice["preset"] == false).count()
}

#[test]
fn a_recording_becomes_a_voice_that_reads_a_script_into_the_project() {
    let mut booth = Booth::new(Duration::ZERO);
    let mut asked = booth.asked();
    asked["consent"] = false.into();
    let refused = booth.client.call("voices.clone", asked.clone());
    let why = refused["error"]["message"].as_str().unwrap();
    assert!(why.contains("I have the right to use this voice"), "{why}");
    asked["consent"] = true.into();

    booth.client.ok("voices.clone", asked);
    let voice = booth.clone_in("done")["voice"].take();
    assert_eq!(
        (&voice["name"], &voice["transcript"], &voice["seconds"]),
        (&json!("Me"), &json!(SAYS), &json!(4.0))
    );
    let id = voice["id"].as_str().unwrap().to_owned();
    let file = booth.server.work().join(format!("data/voices/{id}.json"));
    let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let consent = &saved["consent"]["text"];
    assert_eq!(consent, "I have the right to use this voice");

    let film = booth.server.film(&mut booth.client);
    let which = json!({ "generator": VOICEOVER, "option": "voice" });
    let choices = booth.client.ok("generate.choices", which);
    let ours = json!({ "value": id, "label": "Me (yours)" });
    assert!(choices.as_array().unwrap().contains(&ours), "{choices}");
    let script = json!({
        "generator": VOICEOVER, "kind": "audio", "prompt": "Hello there.", "options": { "voice": id },
    });
    booth.client.ok("generate.start", script);
    let jobs = booth.client.request("generate.jobs", json!({}));
    let over =
        |jobs: &Value| !["running", "importing"].contains(&jobs[0]["phase"].as_str().unwrap());
    let job = booth.client.event_where(jobs, over)[0].take();
    assert_eq!(job["phase"], "done", "{job}");
    let sounds = fs::read_dir(film.join("media/generated"))
        .unwrap()
        .flatten();
    let longest = sounds.map(|it| it.metadata().unwrap().len()).max();
    assert!(longest > Some(20_000), "{longest:?} bytes of sound");

    booth.client.ok("voices.remove", json!({ "id": id }));
    let state = |state: &Value| cloned(state) == 0;
    booth.client.event_where(booth.states, state);
    assert!(!file.exists());
}

#[test]
fn a_cancelled_clone_leaves_no_voice_and_makes_room_for_the_next() {
    let mut booth = Booth::new(Duration::from_millis(150));
    let asked = booth.asked();
    booth.client.ok("voices.clone", asked.clone());
    let downloads = |state: &Value| {
        let status = state["clone"]["status"].as_str();
        status.is_some_and(|it| it.starts_with("Downloading the voice model"))
    };
    booth.client.event_where(booth.states, downloads);
    let second = booth.client.call("voices.clone", asked.clone());
    assert!(
        second["error"]["message"]
            .as_str()
            .unwrap()
            .contains("already")
    );
    booth.client.ok("voices.cancel", json!({}));
    let state = booth
        .client
        .event_where(booth.states, |state| state["clone"]["phase"] == "cancelled");
    assert_eq!(cloned(&state), 0);
    booth.client.ok("voices.clone", asked);
}

#[test]
fn an_agent_clones_a_voice_only_when_the_user_confirms() {
    let steps = |name: &str| {
        let asked = json!({ "media": "me", "name": name, "seconds": 4, "transcript": SAYS });
        json!([call("voice_clone", asked), call("voice_list", json!({}))])
    };
    let plan = json!([steps("Not me"), steps("Me")]);
    let mut talk = Talk::with(&plan, &[], |options| {
        with_a_tiny_model(options, Duration::ZERO)
    });
    let media = json!({
        "id": "me", "kind": "audio", "name": "me.wav", "path": hum(&talk.server.work()),
        "probe": { "frames": 180, "fps": 30, "hasAudio": true },
    });
    let ops = json!([{ "op": "add_media", "media": media }]);
    talk.client.ok("project.edit", json!({ "ops": ops }));
    talk.turn(
        &json!({ "prompt": "Clone my voice", "access": "auto" }),
        false,
    );
    talk.turn(
        &json!({ "prompt": "Clone my voice", "access": "auto" }),
        true,
    );
    let answers = talk.answers();
    answers[0].expect_refused("didn't confirm");
    assert!(!answers[1].text.contains("Not me"));
    let voice = answers[2].expect_ok().json()["voice"].take();
    assert_eq!(voice["name"], "Me");
    let list = answers[3].expect_ok().json();
    assert!(
        list["voices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|it| it["id"] == voice["id"])
    );
}

//! The levels that the window's mix needs are measured when a project first needs them.

mod support;

use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::{Value, json};
use support::{Connection, Server};
use uncut_engine::MediaLibrary;

const PATIENCE: Duration = Duration::from_secs(20);
const WHILE: Duration = Duration::from_millis(300);

struct Stage {
    server: Server,
    client: Connection,
    jobs: u64,
    told: Receiver<()>,
    voice: String,
    music: String,
}

impl Stage {
    /// A window with a project that has a voice and music on tracks of their own.
    fn new() -> Self {
        let server = Server::start();
        let mut client = server.connect();
        server.film(&mut client);
        let (tell, told) = channel();
        server.service.measure_for_the_mix(move || {
            let _ = tell.send(());
        });
        let imports = client.request("media.jobs", json!({}));
        let names = ["voice.wav", "music.wav"].map(|name| server.work().join(name));
        for (name, pitch) in names.iter().zip([440, 220]) {
            make_tone(name, pitch);
        }
        client.ok("media.import", json!({ "paths": names }));
        client.event_where(imports, |jobs| jobs[0]["phase"] == "done");
        let project = client.ok("project.get", json!({}));
        let media = project["project"]["media"].as_array().unwrap();
        let id_of = |name: &str| {
            let mut media = media.iter();
            let media = media.find(|media| media["name"] == name).unwrap();
            media["id"].as_str().unwrap().to_owned()
        };
        let (voice, music) = (id_of("voice.wav"), id_of("music.wav"));
        let jobs = client.request("analysis.jobs", json!({}));
        let mut stage = Self {
            server,
            client,
            jobs,
            told,
            voice,
            music,
        };
        let (voice, music) = (stage.voice.clone(), stage.music.clone());
        stage.edit(&[
            track("voice"),
            track("music"),
            sound("voice", &voice),
            sound("music", &music),
        ]);
        stage
    }

    fn edit(&mut self, ops: &[Value]) {
        self.client.ok("project.edit", json!({ "ops": ops }));
    }

    fn duck_music(&mut self) {
        let duck = json!({ "module": "audio.duck", "params": { "under": ["voice"] } });
        self.edit(&[json!({ "op": "update_track", "track": "music", "set": {
            "mixer": { "effects": [duck] },
        } })]);
    }

    fn is_known(&self, media: &str) -> bool {
        let footage = self.server.service.footage();
        footage.envelope(&media.to_owned()).is_some()
    }

    /// The only analysis, once it is in one of these phases.
    fn job_in(&mut self, phases: &[&str]) -> Value {
        let jobs = self.client.event_where(self.jobs, |jobs| {
            let phase = jobs[0]["phase"].as_str();
            phase.is_some_and(|phase| phases.contains(&phase))
        });
        assert_eq!(jobs.as_array().unwrap().len(), 1, "{jobs}");
        jobs[0].clone()
    }
}

fn make_tone(file: &Path, pitch: u32) {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-threads", "2", "-f", "lavfi", "-i"]);
    ffmpeg.arg(format!("sine=frequency={pitch}:duration=2"));
    assert!(ffmpeg.arg(file).status().unwrap().success());
}

fn track(id: &str) -> Value {
    json!({ "op": "add_track", "track": { "id": id, "kind": "audio", "name": id } })
}

fn sound(track: &str, media: &str) -> Value {
    json!({ "op": "insert_item", "track": track, "item": {
        "id": format!("in-{track}"), "type": "audio", "media": media,
        "in": 0, "start": 0, "duration": 60,
    } })
}

#[test]
fn what_others_duck_under_is_measured_once_and_told() {
    let mut stage = Stage::new();
    assert!(stage.told.recv_timeout(WHILE).is_err());
    assert!(!stage.is_known(&stage.voice));
    stage.duck_music();
    let done = stage.job_in(&["done"]);
    assert_eq!(done["analyzer"], "loudness");
    assert_eq!(done["mediaId"], json!(stage.voice));
    stage.told.recv_timeout(PATIENCE).expect("told");
    assert!(stage.is_known(&stage.voice) && !stage.is_known(&stage.music));

    stage.client.ok("project.undo", json!({}));
    stage.client.ok("project.redo", json!({}));
    assert!(stage.told.recv_timeout(WHILE).is_err());
    assert_eq!(stage.client.event_count(stage.jobs), 0);
}

#[test]
fn what_noise_is_taken_out_of_is_measured_too() {
    let mut stage = Stage::new();
    let clean = json!({ "effects": [{ "module": "audio.denoise" }] });
    stage.edit(&[json!({ "op": "update_track", "track": "music", "set": { "mixer": clean } })]);
    assert_eq!(stage.job_in(&["done"])["mediaId"], json!(stage.music));
    stage.told.recv_timeout(PATIENCE).expect("told");
    assert!(stage.is_known(&stage.music) && !stage.is_known(&stage.voice));
}

#[test]
fn what_an_export_measured_is_told_when_it_ends() {
    let mut stage = Stage::new();
    stage.server.service.hold_analyses(true);
    stage.duck_music();
    let id = stage.job_in(&["queued", "running"])["id"].clone();
    stage.client.ok("analysis.cancel", json!({ "jobId": id }));
    stage.job_in(&["cancelled"]);
    assert!(stage.told.recv_timeout(WHILE).is_err());
    let output = stage.server.work().join("film.mp4");
    let asked = json!({ "output": output, "quality": "draft", "loudness": "off" });
    stage.client.ok("export.start", asked);
    stage.told.recv_timeout(PATIENCE).expect("told");
    assert!(stage.is_known(&stage.voice));
}

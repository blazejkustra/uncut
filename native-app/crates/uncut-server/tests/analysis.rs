//! Analyses and speech models over the network, with programs of our own in the place of ffmpeg and
//! whisper-cli.

mod support;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use support::{Connection, Server};
use uncut_server::Options;

/// Waits for `go`, then says that there is no sound.
const FFMPEG: &str = r#"
echo "$*" >> "$here/began"
while [ ! -e "$here/go" ]; do sleep 0.02; done
echo "Stream map '0:a:0' matches no streams." >&2
exit 1
"#;

struct Stage {
    server: Server,
    client: Connection,
    jobs: u64,
    film: PathBuf,
}

impl Stage {
    /// A project with the media "talk", and speech models that come from `address`.
    fn new(address: &str) -> Self {
        let server = Server::start_with(|folder, options| {
            program(&folder.join("bin"), "ffmpeg", FFMPEG);
            Options {
                tools_path: folder.join("bin").into(),
                speech_model_address: Some(address.to_owned()),
                ..options
            }
        });
        let mut client = server.connect();
        let film = server.film(&mut client);
        let file = server.work().join("talk.mp4");
        fs::write(&file, "talk").unwrap();
        let talk = json!({
            "id": "talk", "kind": "video", "name": "talk.mp4", "path": file,
            "probe": { "frames": 90, "fps": 30, "hasAudio": true },
        });
        let logo = json!({ "id": "logo", "kind": "image", "name": "logo", "path": "/logo.png" });
        let ops = json!([
            { "op": "add_media", "media": talk }, { "op": "add_media", "media": logo },
        ]);
        client.ok("project.edit", json!({ "ops": ops }));
        let jobs = client.request("analysis.jobs", json!({}));
        assert_eq!(client.event(jobs), json!([]));
        Self {
            server,
            client,
            jobs,
            film,
        }
    }

    fn start(&mut self, analyzer: &str) -> Value {
        let asked = json!({ "mediaId": "talk", "analyzers": [analyzer] });
        self.client.ok("analysis.start", asked)[0].take()
    }

    fn go(&self) {
        fs::write(self.server.work().join("bin/go"), "").unwrap();
    }

    fn has_begun(&self) -> bool {
        self.server.work().join("bin/began").exists()
    }

    /// The first job once it is in this phase.
    fn job_in(&mut self, phase: &str) -> Value {
        let is_there = |jobs: &Value| jobs[0]["phase"] == phase;
        self.client.event_where(self.jobs, is_there)[0].take()
    }
}

fn program(folder: &Path, name: &str, script: &str) {
    fs::create_dir_all(folder).unwrap();
    let path = folder.join(name);
    fs::write(
        &path,
        format!("#!/bin/sh\nhere='{}'\n{script}", folder.display()),
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A server with every model, each a few bytes long.
fn model_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for connection in listener.incoming() {
            let mut connection = connection.unwrap();
            let lines = BufReader::new(&connection).lines().map_while(Result::ok);
            lines.take_while(|line| !line.is_empty()).for_each(drop);
            let answer = "HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\na model";
            connection.write_all(answer.as_bytes()).unwrap();
        }
    });
    address
}

#[test]
fn an_analysis_runs_when_it_is_asked_for() {
    let mut stage = Stage::new("http://127.0.0.1:9");
    thread::sleep(Duration::from_millis(200));
    assert!(!stage.has_begun());
    let started = stage.start("silence");
    assert_eq!(
        (&started["analyzer"], &started["state"]),
        (&json!("loudness"), &json!("queued"))
    );
    let running = stage.job_in("running");
    assert_eq!(running["id"], started["jobId"]);
    assert_eq!(running["mediaIds"], json!(["talk"]));
    assert_eq!(running["projectDir"], json!(stage.film));
    let ask = json!({ "mediaId": "talk", "analyzer": "loudness" });
    assert_eq!(
        stage.client.ok("analysis.cached", ask.clone()),
        json!({ "result": null })
    );
    stage.go();
    let done = stage.job_in("done");
    assert_eq!(done["progress"].as_f64(), Some(1.0));
    let cached = stage.client.ok("analysis.cached", ask);
    assert_eq!(cached, json!({ "result": { "hasAudio": false } }));
    let without = json!({ "mediaId": "talk", "analyzer": "loudness", "omit": ["hasAudio"] });
    assert_eq!(
        stage.client.ok("analysis.cached", without),
        json!({ "result": {} })
    );
    assert_eq!(
        stage.start("loudness"),
        json!({ "analyzer": "loudness", "state": "done" })
    );
}

#[test]
fn a_job_ends_when_it_is_cancelled_or_its_project_closes() {
    let mut stage = Stage::new("http://127.0.0.1:9");
    let started = stage.start("loudness");
    stage
        .client
        .ok("analysis.cancel", json!({ "jobId": started["jobId"] }));
    stage.job_in("cancelled");
    let again = stage.start("beats");
    assert_eq!(again["state"], "queued");
    stage.client.ok("project.close", json!({}));
    stage.client.event_where(stage.jobs, |jobs| {
        let jobs = jobs.as_array().unwrap();
        jobs.len() == 2 && jobs.iter().all(|job| job["phase"] == "cancelled")
    });
    let ask = json!({ "mediaId": "talk" });
    let refused = stage.client.error("analysis.start", ask);
    let no_project = json!({
        "_tag": "AnalysisError", "reason": "no-project", "message": "Open a project first.",
    });
    assert_eq!(refused, no_project);
}

#[test]
fn what_cant_be_analysed_is_refused_with_a_sentence() {
    let mut stage = Stage::new("http://127.0.0.1:9");
    let refusal = |stage: &mut Stage, asked: Value| {
        let refused = stage.client.error("analysis.start", asked);
        assert_eq!(refused["_tag"], "AnalysisError");
        let text = |key: &str| refused[key].as_str().unwrap().to_owned();
        (text("reason"), text("message"))
    };
    let (reason, message) = refusal(&mut stage, json!({ "mediaId": "nobody" }));
    assert_eq!(reason, "unknown-media");
    assert_eq!(message, "There's no media \"nobody\" in this project.");
    let (reason, _) = refusal(
        &mut stage,
        json!({ "mediaId": "talk", "analyzers": ["smell"] }),
    );
    assert_eq!(reason, "unknown-analyzer");
    fs::remove_file(stage.server.work().join("talk.mp4")).unwrap();
    let (reason, message) = refusal(&mut stage, json!({ "mediaId": "talk" }));
    assert_eq!(reason, "failed");
    assert!(message.starts_with("Couldn't analyse talk: The file isn't there any more:"));
    let logo = json!({ "mediaId": "logo", "analyzers": ["transcript"] });
    let nothing = stage.client.ok("analysis.start", logo);
    assert_eq!(
        nothing,
        json!([{ "analyzer": "transcript", "state": "done" }])
    );
    assert!(!stage.has_begun());
}

#[test]
fn a_speech_model_is_chosen_and_downloaded() {
    let stage = Stage::new(&model_server());
    let mut client = stage.client;
    let states = client.request("transcription.state", json!({}));
    let first = client.event(states);
    assert_eq!(first["selected"], "large-v3-turbo-q5_0");
    assert_eq!(first["downloads"], json!([]));
    let models = first["models"].as_array().unwrap();
    assert!(!models.is_empty() && models.iter().all(|model| model["installed"] == false));

    client.ok("transcription.selectModel", json!({ "model": "base" }));
    client.event_where(states, |state| state["selected"] == "base");
    let saved = fs::read_to_string(stage.server.work().join("data/settings.json")).unwrap();
    assert!(saved.contains("\"base\""), "{saved}");
    client.ok("transcription.download", json!({}));
    let done = client.event_where(states, |state| state["downloads"][0]["phase"] == "done");
    let expected = json!([{ "model": "base", "phase": "done", "received": 7, "total": 7 }]);
    assert_eq!(done["downloads"], expected);
    let file = stage.server.work().join("data/models/ggml-base.bin");
    assert_eq!(fs::read(&file).unwrap(), b"a model");
    fs::remove_file(file).unwrap();
    let again = client.request("transcription.state", json!({}));
    let state = client.event(again);
    let models = state["models"].as_array().unwrap();
    assert!(models.iter().all(|model| model["installed"] == false));

    client.ok("transcription.cancelDownload", json!({}));
    let refused = client.error("transcription.selectModel", json!({ "model": "huge" }));
    let message = "There's no speech model \"huge\".";
    let unknown =
        json!({ "_tag": "TranscriptionError", "reason": "unknown-model", "message": message });
    assert_eq!(refused, unknown);
}

//! Subtitles that come with an import, and go out in a file of their own or with a video.

mod support;

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};
use support::{Connection, Server};

const SRT: &str = "1\n00:00:00,500 --> 00:00:01,500\nHello there\n\n\
                   2\n00:00:01,500 --> 00:00:02,500\nTwo lines\nof text\n";

struct Stage {
    server: Server,
    client: Connection,
    film: PathBuf,
}

impl Stage {
    /// A film with a title of three seconds.
    fn new() -> Self {
        let server = Server::start();
        let mut client = server.connect();
        let film = server.film(&mut client);
        let title = json!({ "op": "insert_item", "track": "text", "item": {
            "id": "title", "type": "text", "start": 0, "duration": 90, "text": "Title",
            "style": { "preset": "text.title" },
        } });
        client.ok("project.edit", json!({ "ops": [title] }));
        Self {
            server,
            client,
            film,
        }
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.server.work().join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn import(&mut self, paths: &[PathBuf]) -> Value {
        let jobs = self.client.request("media.jobs", json!({}));
        let started = self.client.ok("media.import", json!({ "paths": paths }));
        let is_over = |jobs: &Value| {
            let mut jobs = jobs.as_array().unwrap().iter();
            jobs.any(|job| job["id"] == started["jobId"] && job["phase"] == "done")
        };
        let jobs = self.client.event_where(jobs, is_over);
        jobs.as_array().unwrap().last().unwrap()["result"].clone()
    }

    fn subtitle_tracks(&mut self) -> Vec<Value> {
        let project = self.client.ok("project.get", json!({}))["project"].take();
        let tracks = project["tracks"].as_array().unwrap().iter();
        let named = |track: &&Value| track["name"].as_str().unwrap().starts_with("Subtitles");
        tracks.filter(named).cloned().collect()
    }

    fn save(&mut self, name: &str) -> Value {
        let output = self.server.work().join(name);
        self.client
            .ok("export.subtitles", json!({ "output": output }))
    }

    fn refusal(&mut self, asked: Value) -> (String, String) {
        let refused = self.client.error("export.subtitles", asked);
        assert_eq!(refused["_tag"], "ExportError");
        let text = |key: &str| refused[key].as_str().unwrap().to_owned();
        (text("reason"), text("message"))
    }
}

#[test]
fn imported_subtitles_survive_the_way_out() {
    let mut stage = Stage::new();
    let srt = stage.write("english.srt", SRT);
    let empty = stage.write("empty.vtt", "WEBVTT\n");
    let result = stage.import(&[empty.clone(), srt.clone()]);
    let imported = &result["subtitles"][0];
    assert_eq!(
        (&imported["path"], &imported["cues"]),
        (&json!(srt), &json!(2))
    );
    assert_eq!(result["failed"][0]["path"], json!(empty));
    let tracks = stage.subtitle_tracks();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["id"], imported["track"]);
    let history = ["history.db", "history.db-wal"].map(|name| stage.film.join(name));
    let history = history
        .map(|file| fs::read(file).unwrap_or_default())
        .concat();
    assert!(String::from_utf8_lossy(&history).contains("Import subtitles english.srt"));

    let saved = stage.save("out.srt");
    assert_eq!(
        (&saved["format"], &saved["cues"]),
        (&json!("srt"), &json!(2))
    );
    let first = fs::read_to_string(stage.server.work().join("out.srt")).unwrap();
    assert!(first.contains("Two lines\nof text"), "{first}");
    stage.save("out.vtt");
    stage.client.ok("project.undo", json!({}));
    assert!(stage.subtitle_tracks().is_empty());
    let vtt = stage.server.work().join("out.vtt");
    stage.import(&[vtt]);
    stage.save("again.srt");
    let again = fs::read_to_string(stage.server.work().join("again.srt")).unwrap();
    assert_eq!(again, first);
}

#[test]
fn two_files_become_two_tracks_in_one_edit() {
    let mut stage = Stage::new();
    let paths = [stage.write("a.srt", SRT), stage.write("b.srt", SRT)];
    let result = stage.import(&paths);
    assert_eq!(result["subtitles"].as_array().unwrap().len(), 2);
    let tracks = stage.subtitle_tracks();
    let names: Vec<_> = tracks
        .iter()
        .map(|track| track["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Subtitles 2", "Subtitles"]);
    stage.client.ok("project.undo", json!({}));
    assert!(stage.subtitle_tracks().is_empty());
}

#[test]
fn a_file_goes_nowhere_it_could_do_harm() {
    let mut stage = Stage::new();
    let there = |name: &str| stage.server.work().join(name);
    let (there, own, plain) = (there("there.srt"), there("own.srt"), there("plain.txt"));
    let nowhere = there.join("a.srt");
    let nothing = stage.refusal(json!({ "output": there }));
    assert_eq!(nothing.0, "empty");
    fs::write(&own, SRT).unwrap();
    stage.import(std::slice::from_ref(&own));
    fs::write(&there, "mine").unwrap();
    let own_file = "own.srt is a subtitles file this project imported, and Uncut never writes \
                    over it. Choose another name.";
    let cases = [
        (
            json!({ "output": there }),
            "exists",
            "there.srt already exists in that folder.",
        ),
        (
            json!({ "output": own, "overwrite": true }),
            "source-media",
            own_file,
        ),
        (
            json!({ "output": plain }),
            "invalid-path",
            "Choose where to save the subtitles: a .srt or .vtt file.",
        ),
    ];
    for (asked, reason, message) in cases {
        assert_eq!(
            stage.refusal(asked),
            (reason.to_owned(), message.to_owned())
        );
    }
    assert_eq!(
        stage.refusal(json!({ "output": nowhere })).0,
        "invalid-path"
    );
    assert_eq!(fs::read_to_string(&there).unwrap(), "mine");
    assert_eq!(fs::read_to_string(&own).unwrap(), SRT);
    let known = fs::read_to_string(stage.film.join(".cache/subtitle-sources.json")).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&known).unwrap(), json!([own]));
    stage.client.ok(
        "export.subtitles",
        json!({ "output": there, "overwrite": true }),
    );
    assert!(fs::read_to_string(&there).unwrap().contains("Hello there"));
}

#[test]
fn a_video_takes_its_subtitles_along() {
    let mut stage = Stage::new();
    let own = stage.write("own.srt", SRT);
    let asked = |name: &str, subtitles: Value| {
        let output = own.with_file_name(name);
        json!({
            "output": output, "quality": "draft", "loudness": "off", "subtitles": subtitles,
        })
    };
    let both = json!({ "file": "vtt", "track": true, "language": "pl" });
    let nothing = stage
        .client
        .error("export.start", asked("film.mp4", both.clone()));
    assert_eq!(nothing["reason"], "empty");
    stage.import(std::slice::from_ref(&own));
    let harm = asked("own.mp4", json!({ "file": "srt" }));
    let refused = stage.client.error("export.start", harm);
    assert_eq!(refused["reason"], "source-media");

    let jobs = stage.client.request("export.jobs", json!({}));
    stage.client.ok("export.start", asked("film.mp4", both));
    let is_over = |jobs: &Value| jobs[0].get("finishedAt").is_some();
    let job = stage.client.event_where(jobs, is_over)[0].take();
    assert_eq!(job["phase"], "done", "{job}");
    let side = own.with_file_name("film.vtt");
    assert_eq!(
        (&job["subtitlesFile"], &job["subtitleTrack"]),
        (&json!(side), &json!("pol"))
    );
    let text = fs::read_to_string(side).unwrap();
    assert!(
        text.starts_with("WEBVTT") && text.contains("Hello there"),
        "{text}"
    );
    let probe = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "s", "-show_entries"])
        .args(["stream=codec_name:stream_tags=language", "-of", "csv=p=0"])
        .arg(own.with_file_name("film.mp4"))
        .output();
    assert_eq!(
        String::from_utf8_lossy(&probe.unwrap().stdout).trim(),
        "mov_text,pol"
    );
}

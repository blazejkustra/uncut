//! What the recorded sessions can't have: a computer without ffmpeg, and failures that the
//! TypeScript app tells in ffmpeg's words, with an address in them.

use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::Command;

use crate::support::{Connection, Server};
use serde_json::{Value, json};

fn on_the_web() -> Value {
    json!({ "targetLufs": -14 })
}

fn make_tone(file: &Path) {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-threads", "2", "-f", "lavfi"]);
    ffmpeg.args(["-i", "sine=frequency=440:duration=1.5"]);
    assert!(ffmpeg.arg(file).status().unwrap().success());
}

/// A project that plays a file of a second and a half.
fn with_tone(server: &Server, client: &mut Connection) {
    server.film(client);
    let tone = server.work().join("tone.wav");
    make_tone(&tone);
    let jobs = client.request("media.jobs", json!({}));
    client.ok("media.import", json!({ "paths": [tone] }));
    client.event_where(jobs, |jobs| jobs[0]["phase"] == "done");
    let media = client.ok("project.get", json!({}))["project"]["media"][0]["id"].take();
    let track =
        json!({ "op": "add_track", "track": { "id": "music", "kind": "audio", "name": "Music" } });
    let tone = json!({ "op": "insert_item", "track": "music", "item": {
        "id": "tone", "type": "audio", "media": media, "in": 0, "start": 0, "duration": 45,
    } });
    client.ok("project.edit", json!({ "ops": [track, tone] }));
}

#[test]
fn without_ffmpeg_it_is_refused() {
    let server = Server::start_with(|_, options| uncut_server::Options {
        tools_path: OsString::new(),
        ..options
    });
    let mut client = server.connect();
    server.film(&mut client);
    let refusal = client.error("export.loudness", on_the_web());
    assert_eq!(refusal["_tag"], "ExportError");
    assert_eq!(refusal["reason"], "no-ffmpeg");
    let sentence = "ffmpeg isn't installed, and Uncut needs it to measure the loudness.";
    assert_eq!(refusal["message"], sentence);
}

#[test]
fn a_target_out_of_range_and_a_sound_that_is_gone_are_told() {
    let server = Server::start();
    let mut client = server.connect();
    with_tone(&server, &mut client);
    assert!(client.ok("export.loudness", on_the_web())["gainDb"].is_number());
    let refusal = client.error("export.loudness", json!({ "targetLufs": -90 }));
    assert_eq!(refusal["reason"], "empty");
    let out_of_range = "The loudness couldn't be measured: -90 LUFS is out of range [-70 - -5].";
    assert_eq!(refusal["message"], out_of_range);
    fs::remove_file(server.work().join("tone.wav")).unwrap();
    let refusal = client.error("export.loudness", on_the_web());
    assert_eq!(refusal["reason"], "empty");
    let message = refusal["message"].as_str().unwrap();
    assert!(
        message.starts_with("The loudness couldn't be measured: "),
        "{message}"
    );
}

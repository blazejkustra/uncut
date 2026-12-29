//! Projects with small clips made by ffmpeg.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use uncut_analysis::Fingerprint;

use super::{Connection, Server, read_project};

/// Half a second of one colour. Files of two colours have other bytes.
pub fn clip(file: &Path, colour: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let picture = format!("color={colour}:size=64x36:rate=30:duration=0.5");
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-y", "-threads", "2"]);
    ffmpeg.args(["-f", "lavfi", "-i", &picture]);
    ffmpeg.args(["-c:v", "libx264", "-preset", "ultrafast"]);
    ffmpeg.args(["-pix_fmt", "yuv420p", "-threads", "2"]);
    assert!(ffmpeg.arg(file).status().unwrap().success());
}

/// Makes a project with these media and leaves it open.
pub fn project(server: &Server, client: &mut Connection, name: &str, media: &[Value]) -> PathBuf {
    let parent = server.work();
    let asked = json!({ "parentDir": parent, "name": name });
    client.ok("project.create", asked);
    add(client, media);
    parent.join(format!("{name}.uncut"))
}

/// Adds media to the open project as they are, without reading their files.
pub fn add(client: &mut Connection, media: &[Value]) {
    if media.is_empty() {
        return;
    }
    let ops = media.iter();
    let ops = ops.map(|media| json!({ "op": "add_media", "media": media }));
    let ops: Vec<_> = ops.collect();
    client.ok("project.edit", json!({ "ops": ops }));
}

pub fn video(id: &str, path: &Path) -> Value {
    json!({
        "id": id,
        "kind": "video",
        "name": id,
        "path": path,
        "probe": { "frames": 15, "fps": 30, "width": 64, "height": 36, "hasAudio": true },
    })
}

pub fn media_of(project: &Path) -> Vec<Value> {
    read_project(project)["media"].as_array().unwrap().clone()
}

/// Leaves the transcript of a file in the cache of a project, a word a second.
pub fn transcribed(project: &Path, file: &Path, words: &str) {
    let fingerprint = Fingerprint::of(file).unwrap();
    let folder = project.join(".cache/analysis").join(fingerprint.as_str());
    fs::create_dir_all(&folder).unwrap();
    let words = words.split(' ').enumerate();
    let words = words
        .map(|(at, word)| json!({ "text": word, "start": at, "end": at as f64 + 0.5, "p": 1 }));
    let stored = json!({
        "format": "uncut.analysis/0",
        "analyzer": "transcript",
        "version": 2,
        "fingerprint": fingerprint.as_str(),
        "createdAt": "2026-10-14T10:00:00.000Z",
        "result": { "hasAudio": true, "segments": [], "words": words.collect::<Vec<_>>() },
    });
    fs::write(folder.join("transcript.json"), stored.to_string()).unwrap();
}

//! In Auto the agent reads the footage of its film without a question, wherever it lies, and
//! nothing else outside the project.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use crate::support::talk::{Talk, call, edit};
use serde_json::{Value, json};
use tempfile::TempDir;

fn make(source: &str, file: &Path) {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-threads", "2", "-f", "lavfi", "-i", source]);
    ffmpeg.args(["-frames", "1"]).arg(file);
    assert!(ffmpeg.status().unwrap().success());
}

/// A folder of the user, outside the project, with pictures, texts and links between them.
fn footage() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    fs::create_dir(at("in")).unwrap();
    make("color=red:s=64x64", &at("shot.png"));
    make("color=red:s=64x64", &at("other.png"));
    make("color=red:s=64x64", &at("frame.gif"));
    make("sine", &at("sound.wav"));
    for text in ["keys.txt", "keys.png", "keys.mp3"] {
        fs::write(at(text), "user = me\npassword = 1234\n").unwrap();
    }
    symlink(at("keys.txt"), at("door.png")).unwrap();
    symlink(at("other.png"), at("way.png")).unwrap();
    symlink(at("shot.png"), at("same.png")).unwrap();
    folder
}

const LISTED: [&str; 7] = [
    "shot.png",
    "frame.gif",
    "sound.wav",
    "keys.txt",
    "keys.png",
    "keys.mp3",
    "door.png",
];

fn list(talk: &mut Talk, folder: &Path) {
    let listed = LISTED.iter().map(|name| {
        let media = json!({
            "id": name.replace('.', "-"), "path": folder.join(name), "kind": "image", "name": name,
        });
        json!({ "op": "add_media", "media": media })
    });
    let ops: Vec<_> = listed.collect();
    talk.client.ok("project.edit", json!({ "ops": ops }));
}

fn own(tool: &str, file: &Path) -> Value {
    json!({ "builtin": tool, "args": { "file_path": file } })
}

/// Whether each call of a tool of the agent's own ran, when the user says no to every question.
fn ran(talk: &mut Talk, access: &str) -> Vec<bool> {
    talk.turn(&json!({ "prompt": "Look", "access": access }), false);
    let decided = talk.lines("results.jsonl").into_iter();
    let decided = decided.filter(|it| it["builtin"].is_string());
    decided
        .map(|it| it["decision"]["behavior"] == "allow")
        .collect()
}

#[test]
fn footage_of_the_film_is_read_without_a_question_and_nothing_else_is() {
    let folder = footage();
    let place = folder.path();
    let cases = [
        ("shot.png", true),
        ("in/../shot.png", true),
        ("same.png", true),
        ("frame.gif", true),
        ("sound.wav", true),
        ("other.png", false),
        ("way.png", false),
        ("keys.txt", false),
        ("keys.png", false),
        ("keys.mp3", false),
        ("door.png", false),
    ];
    let mut steps: Vec<_> = cases
        .iter()
        .map(|(name, _)| own("Read", &place.join(name)))
        .collect();
    steps.push(own("Write", &place.join("shot.png")));
    let mut talk = Talk::new(&json!([steps]), &[]);
    list(&mut talk, place);
    let ran = ran(&mut talk, "auto");
    for ((name, is_free), ran) in cases.iter().zip(&ran) {
        assert_eq!(ran, is_free, "{name}");
    }
    assert_eq!(ran.last(), Some(&false), "a write");
}

#[test]
fn footage_of_a_copy_counts_too_and_only_in_auto() {
    let folder = footage();
    let shot = folder.path().join("shot.png");
    let mut gone = edit(
        &[json!({ "op": "delete_media", "media": "shot-png" })],
        "Not here",
    );
    gone["args"]["project"] = "open".into();
    let copy = call(
        "format_change",
        json!({ "format": "9:16", "where": "copy" }),
    );
    let read = call("project_read", json!({}));
    let steps = [read, copy, gone, own("Read", &shot)];
    let mut talk = Talk::new(&json!([steps, [own("Read", &shot)]]), &[]);
    list(&mut talk, folder.path());
    assert_eq!(ran(&mut talk, "auto"), [true]);
    let media = crate::support::read_project(&talk.film)["media"].clone();
    assert_eq!(media.as_array().unwrap().len(), LISTED.len() - 1);
    assert_eq!(ran(&mut talk, "ask"), [true, false]);
}

//! What an agent does with what Apple's Vision sees in the footage.
#![cfg(target_os = "macos")]

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::support::projects::video;
use crate::support::talk::{Talk, edit, read};
use crate::support::{insert_title, read_project};

/// A patch that goes to the right by 160 pixels a second.
fn moving_patch(file: &Path) {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-y", "-threads", "2", "-filter_threads", "2"]);
    ffmpeg.args(["-f", "lavfi", "-i", "color=0x31465c:s=1280x720:r=30:d=2"]);
    ffmpeg.args(["-f", "lavfi", "-i", "testsrc2=s=180x180:r=30:d=2"]);
    ffmpeg.args(["-filter_complex", "[0:v][1:v]overlay=x='120+t*160':y=270"]);
    ffmpeg.args(["-c:v", "libx264", "-preset", "ultrafast"]);
    ffmpeg.args(["-pix_fmt", "yuv420p", "-threads", "2"]);
    assert!(ffmpeg.arg(file).status().unwrap().success());
}

fn item<'a>(project: &'a Value, id: &str) -> &'a Value {
    let tracks = project["tracks"].as_array().unwrap().iter();
    let mut items = tracks.flat_map(|track| track["items"].as_array().unwrap());
    items.find(|item| item["id"] == id).unwrap()
}

#[test]
fn an_agent_has_a_title_follow_an_object_and_puts_it_behind_a_person() {
    let track = json!({
        "op": "track", "item": "one", "target": "talk", "at": 0,
        "box": { "x": 170, "y": 395, "w": 290, "h": 290 },
    });
    let behind = json!({ "op": "text_behind_subject", "texts": ["one"] });
    let reframe = json!({ "op": "reframe", "item": "talk" });
    let closer = json!({ "op": "reframe", "item": "talk", "zoom": 2 });
    let steps = [
        read(),
        edit(&[insert_title("one", 0), track], "Follow the patch"),
        read(),
        edit(&[behind], "Behind the person"),
        read(),
        edit(&[reframe], "Reframe"),
        edit(&[closer], "Reframe closer"),
        edit(&[json!({ "op": "track", "item": "one" })], "No box"),
    ];
    let mut talk = Talk::new(&json!([steps]), &[]);
    let file = talk.server.work().join("patch.mp4");
    moving_patch(&file);
    let mut media = video("patch", &file);
    media["probe"] = json!({ "frames": 60, "fps": 30, "width": 1280, "height": 720 });
    let clip = json!({ "id": "talk", "type": "clip", "media": "patch", "in": 0, "duration": 60 });
    talk.client.ok(
        "project.edit",
        json!({ "ops": [
            { "op": "add_media", "media": media },
            { "op": "insert_item", "track": "main", "item": clip },
        ] }),
    );

    talk.turn(&json!({ "prompt": "Go", "access": "auto" }), true);
    let answers = talk.answers();
    answers[1].expect_ok();
    answers[3].expect_ok();
    answers[5].expect_refused("already has the canvas's shape");
    answers[6].expect_refused("No face or person was found in this clip");
    answers[7].expect_refused("target must be a video clip's id.");

    let project = read_project(&talk.film);
    let keys = item(&project, "one")["keys"].as_array().unwrap();
    let x = |key: &Value| key["x"].as_f64().unwrap();
    let moved = x(&keys[keys.len() - 1]) - x(&keys[0]);
    assert!((200.0..260.0).contains(&moved), "{moved} px in 29 frames");
    let copy = &project["tracks"][0]["items"][0];
    assert_eq!(copy["effects"][0]["module"], "effect.cutout", "{copy}");
}

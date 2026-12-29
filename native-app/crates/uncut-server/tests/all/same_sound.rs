//! Recordings of the same thing are lined up by what they heard.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::support::projects::video;
use crate::support::read_project;
use crate::support::talk::{Talk, edit, read};

/// Noise that comes and goes like syllables, another one for every seed.
fn room(seed: u32, from: f64, seconds: f64) -> String {
    let until = from + seconds;
    format!(
        "anoisesrc=seed={seed}:r=48000:d={until},asetnsamples=9600,\
         volume=eval=frame:volume='if(eq(n,0),st(0,{seed}));gt(random(0),0.4)*random(0)',atrim={from},asetpts=PTS-STARTPTS"
    )
}

fn make(arguments: &[&str], file: &Path) {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-y", "-threads", "2", "-filter_threads", "2"]);
    ffmpeg.args(arguments).arg(file);
    assert!(ffmpeg.status().unwrap().success());
}

/// A camera on Main that heard the talk quietly from its 12.5th second on, the microphone that
/// recorded all of it, and the sound of another evening.
fn film(plan: &Value) -> Talk {
    let mut talk = Talk::new(plan, &[]);
    let place = talk.server.work();
    let files = ["camera.mp4", "mic.wav", "other.wav"].map(|name| place.join(name));
    let heard = room(1, 12.5, 30.0);
    let quietly = "[1]volume=0.05[talk];[talk][2]amix=normalize=0";
    let hiss = "anoisesrc=seed=9:r=44100:d=30:a=0.003";
    let camera = [
        &["-f", "lavfi", "-i", "color=gray:s=64x36:r=30:d=30"][..],
        &["-f", "lavfi", "-i", &heard, "-f", "lavfi", "-i", hiss],
        &["-filter_complex", quietly, "-ar", "44100"],
        &["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"],
    ];
    make(&camera.concat(), &files[0]);
    make(&["-f", "lavfi", "-i", &room(1, 0.0, 60.0)], &files[1]);
    make(&["-f", "lavfi", "-i", &room(3, 0.0, 60.0)], &files[2]);
    let sound = |id: &str, file: &Path| {
        json!({ "id": format!("{id}-file"), "kind": "audio", "name": id, "path": file,
            "probe": { "frames": 1800, "hasAudio": true } })
    };
    let mut camera = video("camera-file", &files[0]);
    camera["name"] = json!("camera");
    camera["probe"]["frames"] = json!(900);
    let item = |id: &str, kind: &str, start: u32, duration: u32| json!({ "id": id, "type": kind, "media": format!("{id}-file"), "start": start, "duration": duration });
    let mut clip = item("camera", "clip", 0, 900);
    clip.as_object_mut().unwrap().remove("start");
    let track =
        |id: &str| json!({ "op": "add_track", "track": { "id": id, "kind": "audio", "name": id } });
    let on =
        |track: &str, item: Value| json!({ "op": "insert_item", "track": track, "item": item });
    talk.client.ok(
        "project.edit",
        json!({ "ops": [
            { "op": "add_media", "media": camera },
            { "op": "add_media", "media": sound("mic", &files[1]) },
            { "op": "add_media", "media": sound("other", &files[2]) },
            on("main", clip), track("first"), track("second"),
            on("first", item("mic", "audio", 200, 1800)),
            on("second", item("other", "audio", 90, 1800)),
        ] }),
    );
    talk
}

fn item(film: &Path, id: &str) -> Value {
    let project = read_project(film);
    let tracks = project["tracks"].as_array().unwrap().iter();
    let mut items = tracks.flat_map(|track| track["items"].as_array().unwrap());
    items.find(|item| item["id"] == id).unwrap().clone()
}

#[test]
fn a_microphone_goes_to_where_the_camera_heard_the_same_and_another_evening_stays() {
    let sync = |items: Value| {
        let op = json!({ "op": "sync_by_sound", "items": items, "sound": items[0] });
        [read(), edit(&[op], "Line up")]
    };
    let mut talk = film(&json!([
        sync(json!(["camera", "other"])),
        sync(json!(["mic", "camera"])),
    ]));
    let before = read_project(&talk.film)["tracks"].clone();
    let is_lined_up = |film: &Path| {
        let mic = item(film, "mic");
        // What the microphone heard before and after the camera is cut off.
        assert_eq!(
            [&mic["start"], &mic["in"], &mic["duration"]],
            [0, 375, 900],
            "{mic}"
        );
        mic
    };

    let asked = json!({ "itemIds": ["camera", "mic", "other"] });
    let answer = talk.client.ok("sound.lineUp", asked);
    let note = answer["note"].as_str().unwrap();
    assert!(note.contains("mic is lined up with camera."), "{note}");
    assert!(note.contains("other doesn't share a sound"), "{note}");
    assert_eq!(answer["bestSound"]["itemId"], "mic");
    is_lined_up(&talk.film);
    assert_eq!(item(&talk.film, "other")["start"], 90);
    let undone = talk.client.ok("project.undo", json!({}));
    assert_eq!(undone["project"]["tracks"], before);

    talk.turn(&json!({ "prompt": "Another", "access": "auto" }), true);
    talk.answers()[1].expect_refused("These two don't share a sound");
    assert_eq!(read_project(&talk.film)["tracks"], before);

    talk.turn(&json!({ "prompt": "Line up", "access": "auto" }), true);
    let answers = talk.answers();
    let done = answers[3].expect_ok();
    let what = "camera at 0:00.0 to 0:30.0: mic from 0:12.5 of its file (0:00.0 to 0:30.0).";
    assert!(done.text.contains(what), "{}", done.text);
    let (mic, camera) = (is_lined_up(&talk.film), item(&talk.film, "camera"));
    assert_eq!(camera["mute"], true);
    assert!(
        camera["link"].is_string() && camera["link"] == mic["link"],
        "{camera} {mic}"
    );
}

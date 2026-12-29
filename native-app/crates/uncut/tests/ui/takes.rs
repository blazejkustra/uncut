//! A talk in several takes: transcribed at once, captioned on one lane, with music under it.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::app::App;
use crate::finding::music;
use crate::real::{clips, import};
use crate::talk::{Talk, WIDE, count};

fn take(talk: &Talk, whole: &Path, seconds: &str) -> PathBuf {
    let path = talk.place.path().join(format!("take {seconds}.mp4"));
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-y", "-threads", "2", "-i"]);
    ffmpeg.arg(whole).args(["-t", seconds, "-c", "copy"]);
    assert!(ffmpeg.arg(&path).status().unwrap().success());
    path
}

fn captions(app: &mut App) -> Vec<Value> {
    let state = app.state();
    let lanes = state["lanes"].as_array().unwrap().iter();
    let clips = lanes.flat_map(|lane| lane["clips"].as_array().cloned().unwrap_or_default());
    clips.filter(|clip| clip["kind"] == "captions").collect()
}

fn is_on(app: &mut App, name: &str) -> bool {
    app.find_role("AXCheckBox", name)["value"] == json!("1")
}

#[test]
fn takes_are_read_at_once_get_one_lane_of_captions_and_push_music_down() {
    let talk = Talk::new();
    let whole = talk.clip();
    let takes = ["7", "8"].map(|seconds| take(&talk, &whole, seconds));
    let song = music(&talk.place.path());
    let mut app = talk.open_at(WIDE);
    import(&mut app, &[&takes[0], &takes[1], &song]);
    app.press("Add take 7.mp4 to the end of the main track");
    app.press("Add take 8.mp4 to the end of the main track");
    app.until("both takes", |app| clips(app, "V1").len() == 2);
    app.key("home");
    app.press("Add song.wav at the playhead");
    app.until("the song", |app| clips(app, "A2").len() == 1);
    app.key("escape");
    app.press("Transcript");
    app.picture("takes-unread");
    app.press("Transcribe all 2");
    app.until("the words of both", |app| count(app) > 20);

    app.press("Make captions");
    app.press("Make");
    app.until("captions", |app| !captions(app).is_empty());
    app.picture("takes-captions");
    assert_eq!(captions(&mut app).len(), 1);
    app.press("Remake captions");
    app.press("Remake");
    app.wait();
    assert_eq!(captions(&mut app).len(), 1);

    let song = app.on_lane("A2", 200.0);
    app.click(song);
    assert!(count(&mut app) > 20, "the takes are still read");
    app.press("Inspector");
    app.press("Ducking");
    app.picture("takes-ducking");
    assert!(is_on(&mut app, "Under Audio"));

    app.resize(1440, 1300);
    app.picture("takes-enlarged");
}

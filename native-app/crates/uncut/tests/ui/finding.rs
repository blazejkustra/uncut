//! What is found out about the media of a film, asked for from their tiles and shown on the lanes,
//! and a film that goes to the Bin.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::app::{App, At, middle};
use crate::real::{Place, clips, import};
use crate::studio::Studio;
use crate::talk::{Talk, WIDE};

fn jobs(app: &mut App, analyzer: &str) -> Vec<Value> {
    let state = app.state_now();
    let jobs = state["analyses"]["jobs"].as_array().cloned();
    let jobs = jobs.unwrap_or_default().into_iter();
    jobs.filter(|job| job["analyzer"] == analyzer).collect()
}

/// Ten seconds of a click every half second.
pub fn music(folder: &Path) -> std::path::PathBuf {
    let path = folder.join("song.wav");
    let clicks = "aevalsrc='0.9*sin(2*PI*900*t)*exp(-60*mod(t,0.5))':s=48000:d=10";
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-threads", "2", "-filter_threads", "2"])
        .args(["-f", "lavfi", "-i", clicks])
        .arg(&path)
        .status();
    assert!(made.unwrap().success());
    path
}

#[test]
fn a_tile_offers_what_can_be_found_out_and_shows_how_it_goes() {
    let talk = Talk::new();
    fs::write(talk.tool("broken"), "").unwrap();
    let mut app = talk.open();
    app.press("Media");
    app.press("More for talk.mp4");
    app.picture("media-menu");
    app.press("Find silences and loudness");
    app.until("measured", |app| {
        jobs(app, "loudness")
            .iter()
            .any(|job| job["phase"] == "Done")
    });
    app.press("More for talk.mp4");
    app.press("Transcribe");
    app.until("the failure", |app| {
        jobs(app, "transcript")
            .iter()
            .any(|job| job["phase"] == "Failed")
    });
    app.picture("media-failed");
    fs::remove_file(talk.tool("broken")).unwrap();
    fs::write(talk.tool("slow"), "").unwrap();
    let button = app.tree().into_iter().rfind(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        name.starts_with("No words.") && name.ends_with("Try again.")
    });
    app.click(middle(&button.expect("a way to try again")));
    app.until("on its way", |app| {
        jobs(app, "transcript")
            .iter()
            .any(|job| job["phase"] == "Running")
    });
    app.picture_now("media-working");
    fs::remove_file(talk.tool("slow")).unwrap();
    app.until("done", |app| {
        jobs(app, "transcript")
            .iter()
            .any(|job| job["phase"] == "Done")
    });
}

#[test]
fn the_beats_of_music_are_on_its_clip_and_clips_snap_to_them() {
    let place = Place::new();
    let song = music(&place.path());
    let mut app = place.with_clip(3);
    import(&mut app, &[&song]);
    app.press("Add song.wav at the playhead");
    app.press("More for song.wav");
    app.press("Find the beats");
    app.until("the beats", |app| {
        let state = app.state_now();
        let beats = state["analyses"]["beats"].as_object().cloned();
        beats.is_some_and(|it| it.values().any(|count| count.as_u64() > Some(12)))
    });
    app.picture("beats");
    let start = |app: &mut App| clips(app, "V1")[0]["start"].as_f64().unwrap();
    let per_frame = app.number("perFrame");
    let wanted = start(&mut app) + 45.0;
    let from = app.on_lane("V1", 20.0);
    let to = At(from.0 + 45.0 * per_frame + 3.0, from.1);
    app.pull(from, to, "");
    app.picture("beats-snap");
    app.pointer("up", to, 1, "");
    app.wait();
    let start = start(&mut app);
    assert!((start - wanted).abs() <= 1.0, "{start} beside {wanted}");
}

#[test]
fn a_ducked_sound_shows_how_far_it_goes_down() {
    let talk = Talk::new();
    let song = music(&talk.place.path());
    let mut app = talk.open();
    app.press("Media");
    import(&mut app, &[&song]);
    app.press("Add song.wav at the playhead");
    app.press("Mixer");
    let add = app.tree().into_iter().rfind(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        name.starts_with("Add an effect to")
    });
    app.click(middle(&add.expect("a strip")));
    app.press("Ducking");
    app.wait();
    app.picture("ducking-mixer");
    app.press("Mixer");
    app.until("measured", |app| {
        jobs(app, "loudness")
            .iter()
            .any(|job| job["phase"] == "Done")
    });
    app.wait();
    app.picture("ducking-line");
}

#[test]
fn a_project_goes_to_the_bin_and_comes_back() {
    let bin = tempfile::tempdir().unwrap();
    let studio = Studio::new(&serde_json::json!([]));
    let studio = studio.with("UNCUT_BIN", bin.path().to_str().unwrap());
    studio.open_at(WIDE).quit();
    let film = studio.place.film();
    let mut app = studio.welcome();
    app.until("the last project", |app| app.find("Continue").is_some());
    let button = app.place("Continue");
    app.right_click(At(button.0, button.1 - 40.0));
    app.press("Move to Bin");
    app.until("in the Bin", |_| bin.path().join("Film.uncut").is_dir());
    assert!(!film.exists());
    app.picture("bin-toast");
    app.press("Put back");
    app.until("back", |_| film.is_dir());
    assert!(!bin.path().join("Film.uncut").exists());
}

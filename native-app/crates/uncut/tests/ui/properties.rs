//! What the Inspector sets is seen in the picture, in the app with its own service.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::app::{App, middle};
use crate::controls::choose;
use crate::finding::music;
use crate::formats::add_title;
use crate::inspector::{at, flip, pick, press, slider, typed};
use crate::real::{Place, clips, import, named};

pub fn open_at(app: &mut App, lane: &str) {
    app.press("Inspector");
    app.resize(1440, 900);
    select(app, lane);
}

pub fn select(app: &mut App, lane: &str) {
    let place = app.on_lane(lane, 30.0);
    app.click(place);
}

/// The colour at a part of the picture.
fn colour_at(app: &mut App, across: f64, down: f64) -> [u8; 3] {
    app.wait();
    let state = app.state();
    let read = |path: String| state.pointer(&path).unwrap().as_f64().unwrap();
    let picture = [0, 1, 2, 3].map(|index| read(format!("/onPicture/picture/{index}")));
    let shot = app.pixels();
    let density = f64::from(shot.width()) / read("/window/0".to_string());
    let x = (picture[0] + picture[2] * across) * density;
    let y = (picture[1] + picture[3] * down) * density;
    let [red, green, blue, _] = shot.get_pixel(x as u32, y as u32).0;
    [red, green, blue]
}

#[test]
fn a_clip_is_cropped_and_silenced_and_says_it_has_no_beat() {
    let place = Place::new();
    let mut app = place.with_clip(4);
    open_at(&mut app, "V1");
    app.until("the footage", |app| colour_at(app, 0.9, 0.3)[2] > 200);
    let before = colour_at(&mut app, 0.9, 0.3);
    flip(&mut app, "Crop");
    typed(&mut app, "Crop, w", "900");
    app.until("the crop", |app| colour_at(app, 0.9, 0.3) != before);
    app.picture("clip-cropped");
    flip(&mut app, "Mute");
    let is_silent = |place: &Place| place.saved().to_string().contains("\"mute\":true");
    app.until("silence", |_| is_silent(&place));
    press(&mut app, "Find beats");
    app.until("an answer", |app| !app.says_now("beats"));
    app.picture("clip-sound");
    app.resize(960, 640);
    app.press("Inspector");
    app.picture("clip-small");
}

#[test]
fn a_background_becomes_a_gradient_of_three_colours_with_grain() {
    let place = Place::new();
    let mut project = place.saved();
    let main = project["tracks"].as_array_mut().unwrap();
    let main = main.iter_mut().find(|it| it["kind"] == "video").unwrap();
    main["items"] = json!([{
        "id": "ground", "type": "component", "component": "component.solid",
        "duration": 90, "props": { "color": "#0B1D3A" },
    }]);
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();
    let mut app = place.open();
    open_at(&mut app, "V1");
    app.until("one colour", |app| {
        colour_at(app, 0.5, 0.95) == [0x0b, 0x1d, 0x3a]
    });
    pick(&mut app, "Fill, One colour", "Linear gradient");
    flip(&mut app, "Middle colour");
    typed(&mut app, "Angle", "180");
    let props = |app: &mut App| app.state()["item"]["props"].clone();
    assert_eq!(props(&mut app)["angle"], 180.0);
    assert_eq!(props(&mut app)["via"], "#2A1A4A");
    app.until("the end colour", |app| colour_at(app, 0.5, 0.98)[0] > 0x33);
    typed(&mut app, "Grain", "40");
    assert_eq!(props(&mut app)["noise"], 0.4);
    app.picture("background");
    pick(&mut app, "Fill, Linear gradient", "One colour");
    assert_eq!(props(&mut app), json!({ "color": "#0B1D3A", "noise": 0.4 }));
}

#[test]
fn a_text_grows_into_the_picture_with_the_move_it_was_given() {
    let place = Place::new();
    add_title(&place);
    let mut app = place.with_clip(4);
    open_at(&mut app, "V2");
    press(&mut app, "Animation");
    pick(&mut app, "In, None", "Zoom");
    typed(&mut app, "From size", "20");
    typed(&mut app, "In length", "1");
    app.focus("AXButton", "Play");
    let frame = |app: &mut App| app.state()["frame"].as_f64().unwrap();
    for _ in 0..12 {
        app.key("right");
    }
    assert_eq!(frame(&mut app), 12.0);
    app.picture("text-growing");
    let first_letter = |app: &mut App| colour_at(app, 0.114, 0.807);
    app.until("footage beside it", |app| first_letter(app)[2] < 60);
    for _ in 0..30 {
        app.key("right");
    }
    app.picture("text-grown");
    app.until("the letter", |app| first_letter(app)[2] > 200);
}

/// Four seconds that go from black to white, so that the light tells the time.
const DAWN: &str = "color=white:s=640x360:r=30:d=4,fade=t=in:st=0:d=4";
const GREY: &str = "color=0x707070:s=640x360:r=30:d=4";

pub fn seek(app: &mut App, time: &str) {
    app.press("Time");
    app.write(time);
    app.key("return");
    app.wait();
}

fn light(app: &mut App) -> f64 {
    f64::from(colour_at(app, 0.5, 0.5)[1])
}

fn until_light(app: &mut App, what: &str, least: f64, most: f64) {
    app.until(what, |app| (least..=most).contains(&light(app)));
}

#[test]
fn a_clip_plays_faster_slower_on_a_ramp_and_backwards() {
    let place = Place::new();
    let mut app = place.with_footage(DAWN);
    open_at(&mut app, "V1");
    let length = |app: &mut App| app.state()["item"]["duration"].as_f64().unwrap();
    seek(&mut app, "1");
    until_light(&mut app, "a quarter", 45.0, 80.0);
    press(&mut app, "Usual speeds");
    app.press("2×");
    assert_eq!(length(&mut app), 60.0);
    until_light(&mut app, "twice as far", 110.0, 145.0);
    app.picture("speed-twice");
    typed(&mut app, "Speed", "0.5");
    assert_eq!(length(&mut app), 240.0);
    until_light(&mut app, "half as far", 15.0, 48.0);
    typed(&mut app, "Speed", "1");
    let is_linked = |app: &mut App| app.state()["item"]["link"].is_string();
    flip(&mut app, "Backwards");
    let said = app.state()["toast"].clone();
    assert_eq!(said, "The sound is unlinked and plays forwards");
    assert!(!is_linked(&mut app));
    until_light(&mut app, "from the other end", 175.0, 212.0);
    app.picture("speed-backwards");
    flip(&mut app, "Backwards");
    until_light(&mut app, "a quarter again", 45.0, 80.0);
    app.key("cmd+z");
    app.key("cmd+z");
    assert!(is_linked(&mut app), "one edit made both");
    choose(&mut app, "Ramp", "Hero");
    let said = app.state()["toast"].clone();
    assert_eq!(said, "The sound is unlinked and keeps its speed");
    assert_ne!(length(&mut app), 120.0);
    app.until("another place", |app| !(45.0..=80.0).contains(&light(app)));
    app.picture("speed-ramp");
}

#[test]
fn an_adjustment_is_seen_has_keys_and_goes_back() {
    let place = Place::new();
    let mut app = place.with_footage(GREY);
    open_at(&mut app, "V1");
    until_light(&mut app, "the footage", 100.0, 125.0);
    let grey = light(&mut app);
    press(&mut app, "Adjust");
    typed(&mut app, "Exposure", "1");
    app.until("brighter", |app| light(app) > grey + 25.0);
    let exposure = slider(&mut app, "Exposure");
    app.double_click(at(&exposure, 0.8));
    app.until("as it was", |app| (light(app) - grey).abs() < 3.0);

    let edge = |app: &mut App| f64::from(colour_at(app, 0.6, 0.5)[1]);
    flip(&mut app, "Crop");
    flip(&mut app, "Add a key for w");
    seek(&mut app, "2");
    typed(&mut app, "Crop, w", "200");
    app.until("the edge cut away", |app| edge(app) < 30.0);
    seek(&mut app, "0.5");
    app.until("still wide between the keys", |app| edge(app) > grey - 5.0);
    app.picture("crop-keys");

    press(&mut app, "Add an effect");
    app.press("Vignette");
    typed(&mut app, "Vignette, amount", "100");
    app.until("dark corners", |app| {
        f64::from(colour_at(app, 0.01, 0.02)[1]) < light(app) - 20.0
    });
    app.picture("effect-vignette");
}

/// The film in a file of this name, at the lowest quality and as loud as it was mixed.
fn exported(app: &mut App, name: &str) -> PathBuf {
    app.press("Export");
    let draft = named(app, "Draft, ");
    app.click(draft);
    choose(app, "Loudness", "As mixed");
    let field = app.place("File name");
    app.click(field);
    app.key("cmd+a");
    app.write(name);
    app.key("cmd+return");
    let is_it = |job: &&Value| job["output"].to_string().contains(name);
    let mut output = None;
    app.until("exported", |app| {
        let jobs = app.state()["exports"].as_array().cloned().unwrap();
        let job = jobs.iter().find(is_it).filter(|job| job["phase"] == "done");
        output = job.and_then(|job| job["output"].as_str().map(PathBuf::from));
        output.is_some()
    });
    app.key("escape");
    output.unwrap()
}

/// The strongest frequency from 200 to 1000 Hz, half a second into a file.
fn pitch(file: &Path) -> f64 {
    let heard = Command::new("ffmpeg")
        .args(["-v", "error", "-threads", "2", "-ss", "0.5", "-i"])
        .arg(file)
        .args([
            "-vn", "-t", "0.5", "-ac", "1", "-ar", "8000", "-f", "s16le", "-",
        ])
        .output()
        .unwrap();
    let (samples, _) = heard.stdout.as_chunks::<2>();
    let samples: Vec<f64> = samples
        .iter()
        .map(|it| f64::from(i16::from_le_bytes(*it)))
        .collect();
    let strength = |hertz: f64| {
        let turn = std::f64::consts::TAU * hertz / 8000.0;
        let parts = samples.iter().enumerate().map(|(index, sample)| {
            let (sin, cos) = (turn * index as f64).sin_cos();
            (sample * cos, sample * sin)
        });
        let (across, up) = parts.fold((0.0, 0.0), |sum, it| (sum.0 + it.0, sum.1 + it.1));
        across.hypot(up)
    };
    let all = (20..=100).map(|tens| f64::from(tens) * 10.0);
    all.max_by(|a, b| strength(*a).total_cmp(&strength(*b)))
        .unwrap()
}

#[test]
fn volume_has_its_ends_and_mute_and_pitch_are_heard_in_the_export() {
    let place = Place::new();
    let mut app = place.with_footage(GREY);
    open_at(&mut app, "V1");
    for (words, kept) in [("-200", -60.0), ("99", 12.0), ("0", 0.0)] {
        typed(&mut app, "Volume", words);
        app.until("the volume", |_| {
            let saved = place.saved();
            let tracks = saved["tracks"].as_array().unwrap();
            let sound = tracks.iter().find(|it| it["kind"] == "audio").unwrap();
            sound["items"][0]["gainDb"].as_f64().unwrap_or(0.0) == kept
        });
    }
    typed(&mut app, "Speed", "2");
    let kept = exported(&mut app, "Kept");
    assert_eq!(pitch(&kept), 440.0);
    flip(&mut app, "Keep the pitch");
    typed(&mut app, "Volume", "-20");
    let follows = exported(&mut app, "Follows");
    assert_eq!(pitch(&follows), 880.0);
    let quieter = loudness(&kept, "0.5", "1") - loudness(&follows, "0.5", "1");
    assert!((18.0..22.0).contains(&quieter), "{quieter}");
    flip(&mut app, "Mute");
    let silent = loudness(&exported(&mut app, "Silent"), "0", "1.5");
    assert!(silent < -80.0, "{silent}");
}

/// How loud the sound of a file is from one second to another, in dB.
fn loudness(file: &Path, from: &str, to: &str) -> f64 {
    let part = format!("atrim={from}:{to},volumedetect");
    let heard = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-threads",
            "2",
            "-filter_threads",
            "2",
            "-i",
        ])
        .arg(file)
        .args(["-vn", "-af", &part, "-f", "null", "-"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&heard.stderr).to_string();
    let mean = said.split("mean_volume: ").nth(1).expect(&said);
    mean.split(' ').next().unwrap().parse().unwrap()
}

#[test]
fn fades_are_heard_in_the_export_and_beats_are_found() {
    let place = Place::new();
    let mut app = place.with_footage(GREY);
    let song = music(&place.path());
    import(&mut app, &[&song]);
    open_at(&mut app, "V1");
    typed(&mut app, "Fade in", "1.5");
    typed(&mut app, "Fade out", "1.5");
    app.picture("sound-fades");
    let output = &exported(&mut app, "Faded");
    let middle = loudness(output, "1.8", "2.2");
    let start = loudness(output, "0", "0.2");
    let end = loudness(output, "3.8", "4");
    assert!(start < middle - 12.0, "{start} {middle}");
    assert!(end < middle - 12.0, "{end} {middle}");

    app.press("Add song.wav at the playhead");
    app.until("the song", |app| {
        app.state()["item"]["type"] == "audio" || app.says("Find beats")
    });
    press(&mut app, "Find beats");
    app.until("the beats", |app| {
        let beats = app.state()["analyses"]["beats"].as_object().cloned();
        beats.is_some_and(|it| it.values().any(|count| count.as_u64() > Some(12)))
    });
    assert!(app.find("Find beats").is_none());
    app.picture("sound-beats");
}

/// From where to where the picture shows white letters, in parts of its width.
fn letters(app: &mut App) -> Option<(f64, f64)> {
    let picture: Vec<f64> = {
        let state = app.state();
        let places = state["onPicture"]["picture"].as_array().unwrap();
        places.iter().map(|it| it.as_f64().unwrap()).collect()
    };
    let window = app.number_in("/window/0");
    let shot = app.pixels();
    let density = f64::from(shot.width()) / window;
    let is_white = |across: u32| {
        (0..picture[3] as u32).any(|down| {
            let x = (picture[0] + f64::from(across)) * density;
            let y = (picture[1] + f64::from(down)) * density;
            let [red, green, blue, _] = shot.get_pixel(x as u32, y as u32).0;
            red.min(green).min(blue) > 180
        })
    };
    let all = 1..picture[2] as u32 - 1;
    let first = all.clone().find(|at| is_white(*at))?;
    let last = all.rev().find(|at| is_white(*at))?;
    Some((f64::from(first) / picture[2], f64::from(last) / picture[2]))
}

#[test]
fn a_text_comes_word_by_word_pulses_and_leaves() {
    let place = Place::new();
    add_title(&place);
    let mut app = place.with_footage("color=0x202020:s=640x360:r=30:d=4");
    let shown = |app: &mut App, time: &str| {
        seek(app, time);
        app.key("escape");
        app.wait();
        letters(app).map_or(0.0, |(first, last)| last - first)
    };
    open_at(&mut app, "V2");
    press(&mut app, "Animation");
    pick(&mut app, "In, None", "Word by word");
    typed(&mut app, "In length", "1");
    pick(&mut app, "Words, Pop", "Rise");
    app.picture("animation-options");
    let whole = shown(&mut app, "1.4");
    app.picture("animation-whole");
    let first_word = shown(&mut app, "0.4");
    app.picture("animation-words");
    assert!(
        first_word > 0.02 && first_word < whole * 0.75,
        "{first_word} {whole}"
    );

    select(&mut app, "V2");
    pick(&mut app, "In, Word by word", "None");
    pick(&mut app, "Loop, None", "Pulse");
    typed(&mut app, "Grow by", "50");
    let sizes = ["1", "1.25", "1.5", "1.75"].map(|time| shown(&mut app, time));
    app.picture("animation-pulse");
    let most = sizes.iter().copied().fold(0.0, f64::max);
    let least = sizes.iter().copied().fold(1.0, f64::min);
    assert!(most > least * 1.2, "{sizes:?}");

    select(&mut app, "V2");
    pick(&mut app, "Loop, Pulse", "None");
    pick(&mut app, "Out, None", "Fade");
    typed(&mut app, "Out length", "1");
    assert!(shown(&mut app, "1.5") > 0.0);
    assert_eq!(shown(&mut app, "00:00:02:27"), 0.0);
    app.picture("animation-gone");
}

#[test]
fn a_length_is_typed_in_seconds_frames_or_as_a_timecode() {
    let place = Place::new();
    let mut app = place.with_clip(6);
    let clip = app.on_lane("V1", 30.0);
    app.click(clip);
    let retype = |app: &mut App, words: &str| {
        let field = app.find_role("AXIncrementor", "Length");
        app.click(middle(&field));
        app.key("cmd+a");
        app.write(words);
        app.key("return");
    };
    for (words, frames) in [("58f", 58.0), ("2s", 60.0), ("0:03:10", 100.0)] {
        retype(&mut app, words);
        app.until(words, |app| clips(app, "V1")[0]["duration"] == frames);
    }
    retype(&mut app, "a while");
    app.until("the reason", |app| app.says("Can't read \"a while\""));
    app.picture("length-unread");
    assert_eq!(clips(&mut app, "V1")[0]["duration"], 100.0);
}

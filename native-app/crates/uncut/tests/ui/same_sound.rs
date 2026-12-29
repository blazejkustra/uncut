//! Recordings of the same talk go to where they heard the same, and one of them is kept to be heard.

use std::path::Path;

use serde_json::Value;

use crate::app::{App, middle};
use crate::edits::{drop_on, edit};
use crate::inspector::flip;
use crate::properties::seek;
use crate::real::{Place, clips, import, make};

/// Noise that comes and goes like syllables, another one for every seed.
fn room(seed: u32, from: f64, seconds: f64) -> String {
    let until = from + seconds;
    format!(
        "anoisesrc=seed={seed}:r=48000:d={until},asetnsamples=9600,volume=eval=frame:\
         volume='if(eq(n,0),st(0,{seed}));gt(random(0),0.4)*random(0)',\
         atrim={from},asetpts=PTS-STARTPTS"
    )
}

fn camera(place: &Path) {
    let picture = "testsrc2=s=640x360:r=30:d=30";
    let quietly = format!("{},volume=0.1", room(1, 12.5, 30.0));
    let inputs = ["-f", "lavfi", "-i", picture, "-f", "lavfi", "-i", &quietly];
    let codecs = ["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"];
    make(&[&inputs[..], &codecs[..]].concat(), place);
}

fn items(place: &Place, name: &str) -> Vec<Value> {
    let project = place.saved();
    let media = project["media"].as_array().unwrap().iter();
    let id = media.clone().find(|media| media["name"] == name).unwrap()["id"].clone();
    let tracks = project["tracks"].as_array().unwrap().iter();
    let items = tracks.flat_map(|track| track["items"].as_array().unwrap().clone());
    items.filter(|item| item["media"] == id).collect()
}

fn choose(app: &mut App, name: &str) {
    let entry = middle(&app.find_role("AXMenuItem", name));
    app.click(entry);
}

#[test]
fn a_microphone_is_lined_up_with_the_camera_and_heard_instead_of_it() {
    let place = Place::new();
    let files = ["camera.mp4", "mic.wav", "other.wav"].map(|name| place.path().join(name));
    camera(&files[0]);
    make(&["-f", "lavfi", "-i", &room(1, 15.0, 20.0)], &files[1]);
    make(&["-f", "lavfi", "-i", &room(2, 0.0, 60.0)], &files[2]);
    let mut app = place.open();
    import(&mut app, &[&files[0]]);
    app.press("Add camera.mp4 to the end of the main track");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    drop_on(&mut app, ("A1", 300.0), &files[1], false);
    app.until("the microphone", |app| clips(app, "A2").len() == 1);
    drop_on(&mut app, ("A1", 500.0), &files[2], false);
    app.until("the other sound", |app| clips(app, "A3").len() == 1);
    app.key("alt+cmd+3");
    app.press("Fit the project");

    let select = |app: &mut App, lane: &str, frame: f64| {
        let (camera, sound) = (app.on_lane("V1", 100.0), app.on_lane(lane, frame));
        app.click(camera);
        app.click_with(sound, "shift");
        app.right_click(sound);
    };
    let before = place.saved();
    select(&mut app, "A3", 1500.0);
    app.picture("by-sound-menu");
    choose(&mut app, "Line up by sound");
    app.until("a refusal", |app| {
        app.says("These two don't share a sound, so nothing was moved.")
    });
    app.picture("by-sound-refused");
    assert_eq!(place.saved(), before);

    edit(&mut app, &place, |app| {
        select(app, "A2", 600.0);
        choose(app, "Line up by sound");
        app.until("it says so", |app| {
            app.says("mic.wav is lined up with camera.mp4.")
        });
        app.picture("by-sound-lined-up");
    });
    let mic = &items(&place, "mic.wav")[0];
    assert_eq!([&mic["start"], &mic["duration"]], [75, 600], "{mic}");

    edit(&mut app, &place, |app| {
        flip(app, "Use the sound of mic.wav");
        app.until("it says so", |app| {
            app.says(
                "The film uses the sound of mic.wav. \
                 The sound of camera.mp4 stays at the start and the end.",
            )
        });
        app.picture("by-sound-used");
    });
    let (mic, camera) = (&items(&place, "mic.wav")[0], items(&place, "camera.mp4"));
    let sounds = camera.iter().filter(|item| item["type"] == "audio");
    let sounds: Vec<_> = sounds
        .map(|item| (&item["start"], &item["duration"], &item["mute"]))
        .collect();
    let (heard, muted) = (Value::Null, Value::Bool(true));
    let expected = [(0, 76, &heard), (76, 598, &muted), (674, 226, &heard)];
    let expected = expected.map(|(start, length, mute)| (start.into(), length.into(), mute));
    let expected: Vec<(&Value, _, _)> = expected.iter().map(|it| (&it.0, &it.1, it.2)).collect();
    assert_eq!(sounds, expected);
    assert_eq!(camera[0]["link"], mic["link"]);
    assert!(mic["mute"].is_null() && mic["link"].is_string(), "{mic}");
}

/// Start, end and in point of what is heard of a file, all in the film's frames.
fn heard(place: &Place, name: &str) -> Vec<[f64; 3]> {
    let number = |item: &Value, key: &str| item[key].as_f64().unwrap_or(0.0);
    let sounds = items(place, name).into_iter();
    let sounds = sounds.filter(|item| item["type"] == "audio" && item["mute"] != true);
    let mut heard: Vec<_> = sounds
        .map(|item| {
            let start = number(&item, "start");
            [
                start,
                start + number(&item, "duration"),
                number(&item, "in"),
            ]
        })
        .collect();
    heard.sort_by(|one, other| one[0].total_cmp(&other[0]));
    heard
}

#[test]
fn a_camera_that_was_cut_first_gets_the_good_sound_under_each_piece() {
    let place = Place::new();
    let files = ["camera.mp4", "mic.wav"].map(|name| place.path().join(name));
    camera(&files[0]);
    make(&["-f", "lavfi", "-i", &room(1, 17.0, 43.0)], &files[1]);
    let mut app = place.open();
    import(&mut app, &[&files[0]]);
    app.press("Add camera.mp4 to the end of the main track");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    app.key("alt+cmd+3");
    for time in ["10", "16"] {
        seek(&mut app, time);
        app.key("escape");
        app.key("cmd+b");
    }
    app.until("three pieces", |app| clips(app, "V1").len() == 3);
    let middle_piece = app.on_lane("V1", 400.0);
    app.click(middle_piece);
    app.key("shift+delete");
    app.until("two pieces", |app| clips(app, "V1").len() == 2);
    drop_on(&mut app, ("A1", 100.0), &files[1], false);
    app.until("the microphone", |app| clips(app, "A2").len() == 1);
    app.press("Fit the project");

    edit(&mut app, &place, |app| {
        let (camera, sound) = (app.on_lane("V1", 100.0), app.on_lane("A2", 1000.0));
        app.click(camera);
        app.click_with(sound, "shift");
        app.right_click(sound);
        choose(app, "Line up by sound");
        app.until("it says so", |app| {
            app.says(
                "mic.wav is lined up with the 2 pieces of camera.mp4. \
                 What it recorded besides was cut off.",
            )
        });
        app.picture("pieces-lined-up");
    });
    edit(&mut app, &place, |app| {
        flip(app, "Use the sound of mic.wav");
        app.until("it says so", |app| {
            app.says(
                "The film uses the sound of mic.wav. \
                 The sound of camera.mp4 stays at the start.",
            )
        });
        app.picture("pieces-used");
    });
    let mic = [[135.0, 300.0, 0.0], [300.0, 720.0, 345.0]];
    assert_eq!(heard(&place, "mic.wav"), mic);

    edit(&mut app, &place, |app| {
        let first = app.on_lane("V1", 100.0);
        app.click(first);
        app.key("shift+delete");
    });
    app.picture("pieces-first-deleted");
    assert_eq!(heard(&place, "mic.wav"), [[0.0, 420.0, 345.0]]);
    assert_eq!(heard(&place, "camera.mp4"), Vec::<[f64; 3]>::new());
}

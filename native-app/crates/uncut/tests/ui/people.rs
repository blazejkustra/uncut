//! New format keeps whoever is in the shots in the picture.

use serde_json::Value;

use crate::app::App;
use crate::inspector::flip;
use crate::real::{Place, spans};

const SWITCH: &str = "Keep people in the picture";
const WORK: &str = "Finding the people";

const PERSON: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../uncut-server/tests/support/person.png"
);

/// Four seconds of a drawn person who sits at the left third.
fn sitting() -> String {
    let person = format!("movie='{PERSON}',loop=-1:1:0,setpts=N/30/TB[person]");
    let room = "color=0xb8b0a0:s=1280x720:r=30:d=4[room]";
    format!("{person};{room};[room][person]overlay=x=170:y=255:shortest=1")
}

/// Two seconds of the person at the left, then a cut to another room with the person at the right.
fn cut_together() -> String {
    let person = format!("movie='{PERSON}',loop=-1:1:0,setpts=N/30/TB,split[one][two]");
    let left = "color=0xb8b0a0:s=1280x720:r=30:d=2[lit];[lit][one]overlay=x=170:y=255:shortest=1";
    let right = "color=0x304858:s=1280x720:r=30:d=2[dim];[dim][two]overlay=x=750:y=255:shortest=1";
    format!("{person};{left}[left];{right}[right];[left][right]concat")
}

fn shape(app: &mut App) -> (f64, f64) {
    let canvas = app.state()["canvas"].clone();
    let side = |name: &str| canvas[name].as_f64().unwrap();
    (side("width"), side("height"))
}

fn show_project(app: &mut App) {
    app.key("escape");
    app.key("escape");
}

/// Where the first shot has the face, in the canvas. None when it shows the middle of its picture.
fn face_at(app: &mut App) -> Option<f64> {
    let lane = app.on_lane("V1", 30.0);
    app.click(lane);
    let place: Value = app.state()["item"]["transform"].clone();
    show_project(app);
    Some(place["x"].as_f64()? + place["w"].as_f64()? * 0.273)
}

#[test]
fn a_new_format_keeps_the_speaker_in_the_picture_in_one_step() {
    let place = Place::new();
    let mut app = place.with_footage(&sitting());
    app.press("Inspector");
    show_project(&mut app);
    app.picture("people-wide");
    app.press("New format 9:16");
    app.until("the copy", |app| shape(app) == (1080.0, 1920.0));
    app.until("the speaker", |app| {
        !app.says_now(WORK) && face_at(app).is_some()
    });
    let face = face_at(&mut app).unwrap();
    assert!((500.0..580.0).contains(&face), "{face}");
    app.wait();
    app.picture("people-tall");
    app.press("Undo");
    app.until("the wide film", |app| shape(app) == (1920.0, 1080.0));
    assert_eq!(face_at(&mut app), None);

    flip(&mut app, SWITCH);
    app.press("New format 1:1");
    app.until("another copy", |app| shape(app) == (1080.0, 1080.0));
    assert!(!app.says(WORK));
    assert_eq!(face_at(&mut app), None);
    app.picture("people-switched-off");
}

#[test]
fn a_file_with_a_cut_is_split_there_and_each_shot_keeps_its_person() {
    let split = |app: &mut App| {
        let at = app.on_lane("V1", 20.0);
        app.right_click(at);
        app.press("Split at shot changes");
    };
    let whole = [(0.0, 120.0)];
    let halves = [(0.0, 60.0), (60.0, 60.0)];
    let place = Place::new();
    let mut app = place.with_footage(&cut_together());
    split(&mut app);
    app.until("two pieces", |app| spans(app, "V1") == halves);
    assert_eq!(spans(&mut app, "A1"), halves);
    app.picture("shots-split");
    split(&mut app);
    app.until("why not", |app| app.says("There are no shot changes"));
    app.press("Undo");
    app.until("one piece", |app| spans(app, "V1") == whole);
    assert_eq!(spans(&mut app, "A1"), whole);

    app.press("Inspector");
    show_project(&mut app);
    app.press("New format 9:16");
    app.until("each shot", |app| {
        shape(app) == (1080.0, 1920.0) && spans(app, "V1") == halves
    });
    let lefts = [30.0, 90.0].map(|frame| {
        let at = app.on_lane("V1", frame);
        app.click(at);
        app.state()["item"]["transform"]["x"].as_f64().unwrap()
    });
    assert!(lefts[1] < lefts[0] - 1000.0, "{lefts:?}");
    app.picture("shots-tall");
}

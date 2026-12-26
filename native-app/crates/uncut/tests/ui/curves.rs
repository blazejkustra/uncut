//! The lanes of keys under a track: adding, moving, copying and deleting keys, their easing, the
//! volume and speed ramps.

use serde_json::{Value, json};

use crate::app::{App, At};

/// The place of 100 % and 0 % in a lane of keys.
const TOP: f64 = 8.0 / 46.0;
const BOTTOM: f64 = 38.0 / 46.0;
/// Where 100 % lies when the other key of the lane is larger.
const FULL_SIZE: f64 = 0.63;

fn open(track: &str, curves: &[&str]) -> App {
    let mut app = App::start(&["--sample", "film", "--size", "1440x900"]);
    for curve in curves {
        show_curve(&mut app, track, curve);
    }
    app
}

fn show_curve(app: &mut App, track: &str, curve: &str) {
    let head = app.place(track);
    app.pointer("move", head, 0, "");
    app.press("Keys");
    app.press(curve);
}

fn keys(app: &mut App) -> Value {
    app.state()["item"]["keys"].clone()
}

fn alt_click(app: &mut App, at: At) {
    app.click_with(at, "alt");
}

#[test]
fn keys_are_added_moved_copied_and_deleted() {
    let mut app = open("V1, Footage", &["Opacity"]);
    assert_eq!(app.state()["curves"][0]["name"], "Opacity");
    let first = app.on_curve("Opacity", 20.5, TOP);
    alt_click(&mut app, first);
    assert_eq!(keys(&mut app), json!([{ "frame": 20, "opacity": 1 }]));
    let second = app.on_curve("Opacity", 60.5, 0.5);
    app.double_click(second);
    assert_eq!(keys(&mut app)[1], json!({ "frame": 60, "opacity": 1 }));
    assert_eq!(app.state()["picked"], json!(["shot-1", "Opacity", 60.0]));

    let before = app.number_in("/project/revision");
    let (from, to) = (
        app.on_curve("Opacity", 60.0, TOP),
        app.on_curve("Opacity", 80.0, 0.5),
    );
    app.pull(from, to, "cmd");
    let state = app.state();
    assert_eq!(
        state["shown"]["keys"][1],
        json!({ "frame": 80, "opacity": 0.5 })
    );
    assert_eq!(state["item"]["keys"][1]["frame"], 60);
    app.picture("keys-drag");
    app.pointer("up", to, 1, "cmd");
    assert_eq!(keys(&mut app)[1], json!({ "frame": 80, "opacity": 0.5 }));
    assert_eq!(app.number_in("/project/revision"), before + 1.0);

    let (from, to) = (to, app.on_curve("Opacity", 50.0, BOTTOM));
    app.drag(from, to, "cmd+shift");
    assert_eq!(keys(&mut app)[1], json!({ "frame": 50, "opacity": 0.5 }));
    let (from, to) = (
        app.on_curve("Opacity", 50.0, 0.5),
        app.on_curve("Opacity", 95.0, BOTTOM),
    );
    app.drag(from, to, "cmd+alt");
    let all = keys(&mut app);
    assert_eq!(all.as_array().unwrap().len(), 3);
    assert_eq!(all[2], json!({ "frame": 95, "opacity": 0 }));
    app.picture("keys-lane");

    app.key("delete");
    assert_eq!(keys(&mut app).as_array().unwrap().len(), 2);
    assert_eq!(app.state()["item"]["id"], "shot-1");
    app.key("cmd+z");
    assert_eq!(keys(&mut app).as_array().unwrap().len(), 3);
}

#[test]
fn a_key_bends_and_the_playhead_walks_the_keys() {
    let mut app = open("V1, Footage", &["Scale"]);
    for frame in [10.5, 70.5] {
        let at = app.on_curve("Scale", frame, 0.5);
        alt_click(&mut app, at);
    }
    let (from, to) = (
        app.on_curve("Scale", 70.0, 0.5),
        app.on_curve("Scale", 70.0, 0.25),
    );
    app.drag(from, to, "cmd");
    app.key("[");
    assert_eq!(app.number("frame"), 10.0);
    let first = app.on_curve("Scale", 10.0, FULL_SIZE);
    app.right_click(first);
    app.picture("keys-menu");
    app.press("Spring, bounce");
    assert_eq!(keys(&mut app)[0]["ease"], "spring.bounce");
    assert!(app.find("Easing, Spring, bounce").is_some());
    app.picture("keys-spring");
    app.press("Next key");
    assert_eq!(app.number("frame"), 70.0);
    app.press("Remove the key of scale");
    assert_eq!(keys(&mut app).as_array().unwrap().len(), 1);
    app.press("Close this lane");
    assert_eq!(app.state()["curves"], json!([]));
}

#[test]
fn a_ramp_is_shaped_in_its_lane() {
    let mut app = open("V1, Footage", &[]);
    app.unlink("V1", 20.0);
    app.key("escape");
    show_curve(&mut app, "V1, Footage", "Speed");
    let length = app.clip("shot-1").unwrap().1;
    for frame in [10.5, 80.5] {
        let at = app.on_curve("Speed", frame, 0.5);
        alt_click(&mut app, at);
    }
    assert_eq!(app.clip("shot-1").unwrap().1, length);
    let (from, to) = (
        app.on_curve("Speed", 80.0, 0.5),
        app.on_curve("Speed", 80.0, BOTTOM),
    );
    app.drag(from, to, "cmd");
    let speeds = app.state()["item"]["speedKeys"].clone();
    assert_eq!(speeds[1]["speed"], 0.5);
    assert!(app.clip("shot-1").unwrap().1 > length);
    app.picture("keys-speed");
    app.key("cmd+z");
    assert_eq!(app.clip("shot-1").unwrap().1, length);
}

#[test]
fn the_volume_has_keys_and_a_mark_opens_its_lane() {
    let mut app = open("A2, Music", &["Volume"]);
    for frame in [200.5, 300.5] {
        let at = app.on_curve("Volume", frame, 0.4);
        alt_click(&mut app, at);
    }
    let gains = app.state()["item"]["gainKeys"].clone();
    assert_eq!(
        gains,
        json!([{ "frame": 200, "db": 0 }, { "frame": 300, "db": 0 }])
    );
    app.press("Close this lane");
    let state = app.state();
    let index = state["lanes"].as_array().unwrap().len() - 1;
    let row = &state["lanesTop"][index];
    let mark = app.on_lane("A2", 300.0);
    let bottom = row[1].as_f64().unwrap() * 0.4 - 3.0 - 5.0;
    app.click(At(mark.0, mark.1 + bottom));
    let state = app.state();
    assert_eq!(state["curves"][0]["name"], "Volume");
    assert_eq!(state["frame"], 300.0);
    app.picture("keys-volume");
}

#[test]
fn a_locked_track_keeps_its_keys() {
    let mut app = open("V1, Footage", &["Opacity"]);
    let head = app.place("V1, Footage");
    app.pointer("move", head, 0, "");
    app.press("Lock track");
    let before = app.number_in("/project/revision");
    let at = app.on_curve("Opacity", 40.5, 0.5);
    alt_click(&mut app, at);
    let state = app.state();
    assert_eq!(state["project"]["revision"], before);
    assert!(state["toast"].is_string());
}

//! Edits that are made faster than the service answers.

use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::app::{App, At};
use crate::inspector::press;

const KEY_REPEAT: Duration = Duration::from_millis(30);

/// The film with answers that take seconds, at a frame with what shows there on a lane selected.
fn slow_film(lane: &str, frame: f64) -> App {
    let mut app = App::start(&["--sample", "film", "--fault", "slow"]);
    let at = app.on_lane(lane, frame);
    app.click(at);
    app
}

fn opacity(state: &Value) -> f64 {
    let opacity = &state["shown"]["transform"]["opacity"];
    (opacity.as_f64().unwrap_or(1.0) * 100.0).round()
}

fn revision(state: &Value) -> u64 {
    state["project"]["revision"].as_u64().unwrap()
}

#[test]
fn every_press_of_an_arrow_key_counts() {
    let mut app = slow_film("V1", 150.0);
    app.focus("AXIncrementor", "Opacity");
    app.key("down");
    app.key("down");
    assert_eq!(opacity(&app.state_now()), 98.0);
    let state = app.state();
    assert_eq!((opacity(&state), revision(&state)), (98.0, 3));

    for _ in 0..10 {
        app.key("down");
    }
    assert_eq!(opacity(&app.state_now()), 88.0);
    let state = app.state();
    assert_eq!((opacity(&state), revision(&state)), (88.0, 13));

    for step in 1..=70 {
        app.key("down");
        thread::sleep(KEY_REPEAT);
        assert_eq!(opacity(&app.state_now()), 88.0 - f64::from(step));
    }
    assert!(revision(&app.state_now()) > 13, "answers came in between");
    let state = app.state();
    assert_eq!((opacity(&state), revision(&state)), (18.0, 83));

    app.key("cmd+z");
    app.key("down");
    app.key("down");
    assert_eq!(opacity(&app.state_now()), 17.0);
    assert_eq!(opacity(&app.state()), 17.0);
}

#[test]
fn a_key_right_after_a_button_that_goes_away_is_heard() {
    let mut app = App::film();
    app.press("Inspector");
    let shot = app.on_lane("V1", 50.0);
    app.click(shot);
    press(&mut app, "Add an effect");
    app.press("Vignette");
    let effects = app.state()["item"]["effects"].clone();
    assert!(effects.to_string().contains("vignette"), "{effects}");
    for next in ["cmd+z", "space"] {
        app.focus("AXButton", "Remove vignette");
        app.key("return");
        app.key(next);
        let state = app.state_now();
        assert_eq!(state["playing"], next == "space");
        assert_eq!(state["item"]["effects"] == effects, next == "cmd+z");
    }
}

/// Selects the first title where it is seen, so that arrow keys move it.
fn hold_title(app: &mut App) -> At {
    let at = app.state()["onPicture"]["boxes"][0]["at"].clone();
    let at = At(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    app.click(at);
    assert_eq!(app.selected(), ["title-1"]);
    at
}

/// Where a title begins on the picture, in whole pixels, as nudges leave it.
fn left_edge(state: &Value, id: &str) -> f64 {
    let boxes = state["onPicture"]["boxes"].as_array().unwrap();
    let found = boxes.iter().find(|it| it["id"] == id);
    let found = found.unwrap_or_else(|| panic!("no {id} among {boxes:?}"));
    found["area"][0].as_f64().unwrap().round()
}

#[test]
fn a_nudge_right_after_a_trim_keeps_both() {
    let mut app = slow_film("V2", 40.0);
    let title = hold_title(&mut app);
    let before = left_edge(&app.state(), "title-1");
    let end = app.on_lane("V2", 99.0);
    let to = At(end.0 - 60.0, end.1);
    app.pull(At(end.0 - 3.0, end.1), to, "cmd");
    app.pointer("up", to, 1, "cmd");
    app.click(title);
    for _ in 0..3 {
        app.key("right");
    }
    assert_eq!(left_edge(&app.state_now(), "title-1"), before + 3.0);
    let state = app.state();
    assert_eq!(left_edge(&state, "title-1"), before + 3.0);
    assert!(app.clip("title-1").unwrap().1 < 90.0);
    app.key("cmd+z");
    app.key("cmd+z");
    assert_eq!(app.clip("title-1"), Some((0.0, 99.0)));
}

#[test]
fn a_nudge_right_after_a_paste_moves_what_was_pasted() {
    let mut app = slow_film("V2", 40.0);
    hold_title(&mut app);
    let before = left_edge(&app.state(), "title-1");
    app.key("cmd+c");
    app.key("cmd+v");
    app.key("cmd+v");
    for _ in 0..3 {
        app.key("right");
    }
    let state = app.state();
    assert_eq!(state["selected"], json!(["title-6"]));
    assert_eq!(left_edge(&state, "title-6"), before + 3.0);
    assert!(app.clip("title-5").is_some());
    assert_eq!((&state["toast"], revision(&state)), (&Value::Null, 4));
}

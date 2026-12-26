//! The baseline shortcuts.

use crate::app::App;

#[test]
fn the_arrows_step_and_home_and_end_go_to_the_ends() {
    let mut app = App::film();
    app.key("right");
    app.key("right");
    assert_eq!(app.number("frame"), 2.0);
    app.key("left");
    assert_eq!(app.number("frame"), 1.0);
    app.key("end");
    assert_eq!(app.number("frame"), 630.0);
    app.key("home");
    assert_eq!(app.number("frame"), 0.0);
}

#[test]
fn space_plays_and_k_pauses() {
    let mut app = App::film();
    app.key("space");
    let state = app.tell(serde_json::json!({ "do": "state" }));
    assert_eq!(state["playing"], true);
    std::thread::sleep(std::time::Duration::from_millis(300));
    app.key("k");
    let state = app.state();
    assert_eq!(state["playing"], false);
    let frame = state["frame"].as_f64().unwrap();
    assert!((5.0..60.0).contains(&frame), "{frame}");
    app.key("space");
    app.key("space");
    assert_eq!(app.state()["playing"], false);
}

#[test]
fn s_splits_every_lane_and_the_selection_alone_when_there_is_one() {
    let mut app = App::film();
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    for _ in 0..2 {
        app.key("shift+right");
    }
    app.key("s");
    let state = app.state();
    let counts: Vec<usize> = counts(&state);
    assert_eq!(state["frame"], 60.0);
    assert_eq!(
        counts,
        [4, 6, 6, 1],
        "the playhead isn't over the selection"
    );
    app.key("escape");
    app.key("s");
    let state = app.state();
    assert_eq!(self::counts(&state), [5, 7, 7, 2]);
    assert_eq!(state["project"]["canUndo"], true);
}

fn counts(state: &serde_json::Value) -> Vec<usize> {
    let lanes = state["lanes"].as_array().unwrap();
    lanes
        .iter()
        .map(|lane| lane["clips"].as_array().unwrap().len())
        .collect()
}

#[test]
fn delete_leaves_a_gap_and_undo_and_redo_go_back_and_forth() {
    let mut app = App::film();
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    app.key("delete");
    assert_eq!(app.clip("shot-2"), None);
    assert_eq!(app.clip("voice-2"), None);
    assert_eq!(app.clip("shot-3"), Some((210.0, 105.0)));
    app.key("cmd+z");
    assert_eq!(app.clip("shot-2"), Some((105.0, 105.0)));
    assert_eq!(app.clip("voice-2"), Some((105.0, 105.0)));
    app.key("shift+cmd+z");
    assert_eq!(app.clip("shot-2"), None);
}

#[test]
fn zoom_keys_go_closer_and_back_to_the_whole_project() {
    let mut app = App::film();
    let fit = app.number("perFrame");
    app.key("cmd+=");
    let closer = app.number("perFrame");
    assert!(closer > fit * 1.4);
    app.key("=");
    assert!(app.number("perFrame") > closer * 1.4);
    app.key("cmd+-");
    app.key("-");
    assert!((app.number("perFrame") - fit).abs() < fit * 0.01);
    app.key("=");
    app.key("cmd+0");
    assert!((app.number("perFrame") - fit).abs() < 1e-9);
}

#[test]
fn export_opens_its_sheet_and_close_leaves_the_project() {
    let mut app = App::film();
    app.key("cmd+e");
    assert_eq!(app.state()["sheet"], true);
    assert!(app.find("Export").is_some());
    app.key("escape");
    assert_eq!(app.state()["sheet"], false);
    app.key("cmd+w");
    assert!(app.state()["project"].is_null());
    assert!(app.find("New project").is_some());
}

#[test]
fn keys_leave_a_field_that_is_typed_in_alone() {
    let mut app = App::film();
    app.press("Find");
    app.write("sun");
    app.key("space");
    app.key("s");
    let state = app.state();
    assert_eq!(state["playing"], false);
    assert_eq!(state["project"]["canUndo"], false);
}

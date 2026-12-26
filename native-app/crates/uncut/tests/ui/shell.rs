//! Views, panels, dividers and the transport.

use serde_json::Value;

use crate::app::{App, At};

fn panel(state: &Value, name: &str) -> f64 {
    state["panels"][name].as_f64().unwrap()
}

#[test]
fn views_keep_their_own_panels() {
    let mut app = App::film();
    assert_eq!(app.state()["view"], "Edit");
    app.key("shift+cmd+l");
    assert_eq!(panel(&app.state(), "library"), 0.0);
    app.key("alt+cmd+3");
    let state = app.state();
    assert_eq!(state["view"], "Timeline");
    assert_eq!(panel(&state, "library"), 296.0);
    assert_eq!(panel(&state, "inspector"), 296.0);
    assert_eq!(panel(&state, "timeline"), 544.0);
    app.key("alt+cmd+2");
    let state = app.state();
    assert_eq!(panel(&state, "library"), 0.0);
    assert_eq!(panel(&state, "timeline"), 308.0);
    app.key("shift+cmd+f");
    let state = app.state();
    assert_eq!(state["view"], "Chat");
    assert_eq!(panel(&state, "timeline"), 56.0);
    app.key("shift+cmd+f");
    assert_eq!(app.state()["view"], "Edit");
}

#[test]
fn dividers_drag_and_a_double_click_resets_them() {
    let mut app = App::film();
    let library = app.place("Library width");
    app.drag(library, At(library.0 + 80.0, library.1), "");
    assert_eq!(panel(&app.state(), "library"), 376.0);
    let library = app.place("Library width");
    app.drag(library, At(library.0 + 500.0, library.1), "");
    assert_eq!(panel(&app.state(), "library"), 480.0);
    let library = app.place("Library width");
    app.double_click(library);
    assert_eq!(panel(&app.state(), "library"), 296.0);
    let timeline = app.place("Timeline height");
    app.drag(timeline, At(timeline.0, timeline.1 - 100.0), "");
    assert_eq!(panel(&app.state(), "timeline"), 408.0);
}

#[test]
fn a_narrow_window_shows_the_library_over_the_viewer() {
    let mut app = App::film();
    app.resize(1100, 700);
    let state = app.state();
    assert_eq!(state["panels"]["drawer"], true);
    app.picture("drawer");
    app.key("escape");
    assert_eq!(panel(&app.state(), "library"), 0.0);
}

#[test]
fn the_transport_steps_and_takes_a_typed_time() {
    let mut app = App::film();
    app.press("Next edit");
    assert_eq!(app.number("frame"), 105.0);
    app.press("Previous edit");
    assert_eq!(app.number("frame"), 0.0);
    app.press("Time");
    app.key("cmd+a");
    app.write("0:03");
    app.key("return");
    assert_eq!(app.number("frame"), 90.0);
}

#[test]
fn control_tab_walks_through_the_panels() {
    let mut app = App::film();
    let mut seen = Vec::new();
    for _ in 0..4 {
        app.key("ctrl+tab");
        let tree = app.tree();
        let focused = tree.iter().rfind(|node| node["focused"] == true);
        seen.extend(focused.and_then(|node| node["name"].as_str().map(str::to_string)));
    }
    assert_eq!(seen, ["Library", "Viewer", "Chat", "Timeline"]);
}

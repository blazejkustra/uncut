//! Pictures of every state, saved when `UNCUT_PICTURES` names a folder. What the app draws is
//! compared by eye; the test itself checks that each state can be reached.

use crate::app::App;

#[test]
fn the_views_at_their_usual_size() {
    let mut app = App::film();
    app.key("end");
    for _ in 0..5 {
        app.key("shift+left");
    }
    let at = app.on_lane("V1", 560.0);
    app.click(at);
    app.picture("edit");
    app.key("alt+cmd+3");
    app.picture("timeline");
    app.key("alt+cmd+1");
    app.picture("chat");
    app.key("alt+cmd+2");
    app.key("cmd+e");
    app.picture("export");
    assert_eq!(app.state()["sheet"], true);
}

#[test]
fn the_views_in_the_smallest_window() {
    let mut app = App::film();
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    app.resize(960, 600);
    app.picture("edit-small");
    app.key("alt+cmd+3");
    app.picture("timeline-small");
    app.key("alt+cmd+1");
    app.picture("chat-small");
    assert_eq!(app.state()["window"], serde_json::json!([960.0, 600.0]));
}

#[test]
fn the_welcome_screen_in_three_sizes() {
    let mut app = App::start(&["--size", "1440x900"]);
    app.picture("welcome-large");
    app.resize(1000, 720);
    app.picture("welcome");
    app.resize(760, 560);
    app.picture("welcome-small");
    assert!(app.find("New project").is_some());
}

#[test]
fn menus_and_hints_lie_over_the_panels() {
    let mut app = App::film();
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    app.right_click(at);
    app.picture("menu");
    app.key("escape");
    app.press("Project");
    app.picture("project-menu");
    app.key("escape");
    let undo = app.place("Undo");
    app.pointer("move", undo, 0, "");
    std::thread::sleep(std::time::Duration::from_millis(700));
    app.picture("hint");
    let head = app.place("V1, Footage");
    app.pointer("move", head, 0, "");
    app.picture("head");
    assert_eq!(app.state()["covered"], false);
}

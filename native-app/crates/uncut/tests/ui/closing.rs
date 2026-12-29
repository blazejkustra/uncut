//! Closing a project leads to Welcome, and only Quit quits.

use std::path::Path;

use serde_json::{Value, json};

use crate::app::App;
use crate::export::{sheet, wait_for};
use crate::real::Place;

fn press_red_button(app: &mut App) {
    app.tell(json!({ "do": "perform", "action": "performClose:" }));
}

fn windows(app: &mut App) -> Value {
    app.tell(json!({ "do": "windows" }))
}

/// Where the window is and how large.
fn frame(app: &mut App) -> (Value, Value) {
    let state = app.state();
    (state["windowAt"].clone(), state["window"].clone())
}

fn is_open(app: &mut App) -> bool {
    !app.state()["project"].is_null()
}

/// The windows come back where and as large as they were, as they do for people.
fn start(place: &Place, project: Option<&Path>) -> App {
    let (data, preferences) = (place.data(), place.data().join("ui.json"));
    let mut arguments: Vec<&str> = project.iter().filter_map(|it| it.to_str()).collect();
    arguments.extend(["--data", data.to_str().unwrap()]);
    arguments.extend(["--preferences", preferences.to_str().unwrap()]);
    App::start(&arguments)
}

#[test]
fn the_red_button_leads_to_welcome_and_only_quit_quits() {
    let place = Place::new();
    let mut app = start(&place, None);
    let welcome = frame(&mut app);
    app.press("Continue");
    app.until("open", is_open);
    app.until("larger", |app| frame(app).1 != welcome.1);

    press_red_button(&mut app);
    app.until("closed", |app| !is_open(app));
    app.until("Welcome's own place", |app| frame(app) == welcome);
    assert_eq!(windows(&mut app), 1);
    app.until("the last project", |app| app.says("opened just now"));
    app.picture("closed-by-the-red-button");
    app.press("Continue");
    app.until("open again", is_open);
    app.key("cmd+w");
    app.until("closed again", |app| !is_open(app));

    press_red_button(&mut app);
    app.until("no window", |app| windows(app) == 0);
    app.tell(json!({ "do": "dock" }));
    app.until("a new one", |app| windows(app) == 1);
    assert!(app.says("Continue"));
    app.key("cmd+w");
    app.until("none again", |app| windows(app) == 0);
    app.ask_to_quit_from_outside();
    assert!(app.has_quit());
}

#[test]
fn a_project_that_was_opened_at_once_leaves_welcome_in_the_middle() {
    let place = Place::new();
    let mut app = start(&place, Some(&place.film()));
    app.until("open", is_open);
    let (corner, _) = frame(&mut app);
    press_red_button(&mut app);
    app.until("closed", |app| !is_open(app));
    app.until("in the middle", |app| frame(app).0 != corner);
}

#[test]
fn a_project_closes_with_its_window_when_welcome_is_open_already() {
    let place = Place::new();
    let mut app = start(&place, None);
    app.key("shift+cmd+n");
    app.until("two", |app| windows(app) == 2);
    app.press("Continue");
    app.until("open", is_open);
    press_red_button(&mut app);
    app.until("one", |app| windows(app) == 1);
    assert!(!is_open(&mut app));
    app.until("in its list", |app| app.says("opened just now"));
}

#[test]
fn an_export_goes_on_in_welcome_and_asks_when_its_window_goes() {
    let mut app = sheet();
    app.key("cmd+return");
    wait_for(&mut app, 0, "rendering");
    app.key("escape");
    press_red_button(&mut app);
    app.until("in the list", |app| app.says("Exporting, "));
    press_red_button(&mut app);
    app.until("the question", |app| app.says("Close this window?"));
    app.press("Cancel");
    assert_eq!(windows(&mut app), 1);
}

//! The welcome screen and the form of a new project.

use std::fs;

use serde_json::Value;

use crate::app::App;
use crate::real::{Place, named};

#[test]
fn a_recent_project_opens_and_closing_comes_back() {
    let mut app = App::start(&["--sample", "welcome"]);
    for name in ["New project", "Open", "Continue"] {
        assert!(app.find(name).is_some(), "{name}");
    }
    app.press("Continue");
    let state = app.state();
    assert_eq!(state["project"]["name"], "Croatia, day four");
    assert!(state["window"][0].as_f64().unwrap() >= 960.0);
    app.key("cmd+w");
    let recent = named(&mut app, "Road trip teaser, ");
    app.click(recent);
    assert_eq!(app.state()["project"]["name"], "Road trip teaser");
}

#[test]
fn a_new_project_takes_its_shape_name_and_rate_from_the_form() {
    let mut app = App::start(&["--sample", "welcome"]);
    app.key("cmd+n");
    assert_eq!(app.state()["sheet"], true);
    app.picture("new-project");
    app.write("Harbour at night");
    app.press("Vertical, 1080 × 1920, 30 fps");
    app.press("Create project");
    let state = app.state();
    assert_eq!(state["project"]["name"], "Harbour at night");
    assert_eq!(state["sheet"], false);
    assert!(
        app.find("Fit the project").is_none(),
        "there is nothing to edit yet"
    );
    app.write("Cut it to the beat");
    app.picture("empty-project");
    let field = app.find_role("AXTextArea", "Message to the agent");
    assert_eq!(field["value"], "Cut it to the beat");
    app.press("Edit by hand");
    assert!(app.find("Edit by hand").is_none() && app.find("Fit the project").is_some());
    let field = app.find_role("AXTextArea", "Message to the agent");
    assert_eq!(field["value"], "Cut it to the beat", "the words are lost");
}

#[test]
fn a_name_that_exists_is_refused_with_a_reason() {
    let mut app = App::start(&["--sample", "welcome"]);
    app.key("cmd+n");
    app.write("Drone tests");
    app.press("Create project");
    let state = app.state();
    assert!(state["project"].is_null());
    let tree = app.tree();
    let says = |node: &Value| {
        let text = |field: &str| node[field].as_str().unwrap_or_default().to_string();
        (text("name") + &text("value") + &text("help")).contains("already a project")
    };
    assert!(tree.iter().any(says));
}

#[test]
fn a_name_that_no_folder_can_have_is_kept_and_a_refusal_keeps_the_sheet() {
    let place = Place::new();
    let mut app = place.open();
    app.key("cmd+n");
    app.until("the sheet", |app| app.find("Create project").is_some());
    app.key("cmd+a");
    app.write(&"long ".repeat(30));
    app.press("Create project");
    assert!(app.says("at most 100 characters"));
    app.picture("new-project-long-name");
    app.key("cmd+a");
    app.write("Trip 3/4: Oslo");
    app.until("the folder", |app| app.says("Trip 3-4- Oslo.uncut"));
    app.picture("new-project-other-folder");
    let taken = app.home().join("Movies/Trip 3-4- Oslo.uncut");
    fs::create_dir_all(&taken).unwrap();
    app.press("Vertical, 1080 × 1920, 30 fps");
    app.press("Create project");
    app.until("taken", |app| app.says("already"));
    app.picture("new-project-taken");
    fs::remove_dir(&taken).unwrap();
    app.press("Create project");
    app.until("made", |app| {
        app.state()["project"]["name"] == "Trip 3/4: Oslo"
    });
    let saved = fs::read_to_string(taken.join("project.json")).unwrap();
    let project: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(project["canvas"]["height"], 1920);
}

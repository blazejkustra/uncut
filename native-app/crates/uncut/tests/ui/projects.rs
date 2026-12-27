//! Projects between windows, on the disk and when they are left.

use std::fs;

use serde_json::{Value, json};

use crate::app::App;
use crate::real::{Place, clips, import};
use crate::studio::field;

#[test]
fn files_that_were_moved_are_found_in_the_folder_they_are_in_now() {
    let place = Place::new();
    let mut app = place.with_clip(2);
    fs::create_dir(place.path().join("card")).unwrap();
    let moved = place.path().join("card/shot.mp4");
    fs::rename(place.path().join("shot.mp4"), &moved).unwrap();
    app.key("cmd+w");
    app.until("closed", |app| app.state()["project"].is_null());
    drop(app);

    let mut app = place.open();
    app.until("the notice", |app| app.says("1 file is missing"));
    app.picture("missing-notice");
    app.press("Find the missing files");
    app.picture("missing-sheet");
    let at = app.place("Missing files");
    let card = place.path().join("card");
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": [card] }));
    app.until("found", |app| !app.says("1 file is missing"));
    let path = place.saved()["media"][0]["path"].clone();
    assert_eq!(path, json!(moved));
    app.key("cmd+z");
    app.until("missing again", |app| app.says("1 file is missing"));
}

#[test]
fn a_change_by_another_app_is_told_with_what_it_did() {
    let place = Place::new();
    let mut app = place.with_clip(2);
    let mut saved = place.saved();
    saved["name"] = json!("Film by hand");
    let text = serde_json::to_string_pretty(&saved).unwrap();
    fs::write(place.film().join("project.json"), text).unwrap();
    app.until("the news", |app| {
        let toast = app.state()["toast"].clone();
        toast
            .as_str()
            .is_some_and(|toast| toast.contains("changed this project"))
    });
    app.press("See what");
    app.picture("outside-change");
    assert_eq!(app.state()["project"]["name"], "Film by hand");
    assert_eq!(clips(&mut app, "V1").len(), 1);
}

#[test]
fn leaving_names_a_message_that_was_not_sent() {
    let mut app = App::film();
    let at = field(&mut app);
    app.click(at);
    app.write("Make it shorter");
    app.key("cmd+w");
    app.until("the question", |app| {
        app.says("A message to the agent isn't sent. It won't be kept")
    });
    app.picture("leave-unsent");
    app.press("Discard and leave");
    app.until("closed", |app| app.state()["project"].is_null());
}

#[test]
fn leaving_asks_only_when_something_would_be_lost() {
    let mut app = App::start(&["--sample", "film", "--fault", "save"]);
    let title = app.state()["lanes"][0]["clips"][0].clone();
    let at = app.on_lane("V2", title["start"].as_f64().unwrap() + 30.0);
    app.click(at);
    app.key("delete");
    app.until("the trouble", |app| {
        app.says("Not saved. The disk is full.")
    });
    app.key("cmd+w");
    app.until("the question", |app| app.says("Leave this project?"));
    app.picture("leave");
    app.press("Cancel");
    assert!(!app.state()["project"].is_null());
    app.key("cmd+w");
    app.press("Save");
    app.until("closed", |app| app.state()["project"].is_null());
}

#[test]
fn a_project_opens_in_the_window_that_has_it_else_in_a_new_one() {
    let place = Place::new();
    let mut app = place.open();
    let dir = place.film().display().to_string();
    app.tell(json!({ "do": "open", "path": dir }));
    app.wait();
    assert_eq!(app.tell(json!({ "do": "windows" })), json!(1));

    let clip = place.clip("shot.mp4", 1);
    import(&mut app, &[&clip]);
    let other = place.path().join("Other.uncut");
    copy_project(&place.film(), &other);
    app.tell(json!({ "do": "open", "path": other }));
    app.until("a second window", |app| {
        app.tell(json!({ "do": "windows" })) == json!(2)
    });
    app.until("the other film", |app| {
        app.state()["project"]["dir"] == json!(other)
    });
}

fn copy_project(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir(to).unwrap();
    fs::copy(from.join("project.json"), to.join("project.json")).unwrap();
}

#[test]
fn a_name_has_at_most_a_hundred_letters() {
    let place = Place::new();
    let mut app = place.open();
    app.press("Project");
    app.press("Rename");
    app.write(&"long ".repeat(30));
    app.key("return");
    app.until("renamed", |_| place.saved()["name"] != "Film");
    let name = place.saved()["name"].clone();
    assert_eq!(
        name.as_str().map(|name| name.chars().count() <= 100),
        Some(true)
    );
    assert_eq!(app.state()["trouble"], Value::Null);
}

#[test]
fn files_copied_in_finder_are_pasted_into_the_library() {
    let place = Place::new();
    let mut app = place.open();
    let clip = place.clip("shot.mp4", 1);
    app.tell(json!({ "do": "paste", "paths": [clip], "outside": true }));
    app.until("in the project", |_| {
        place.saved()["media"][0]["name"] == "shot.mp4"
    });
}

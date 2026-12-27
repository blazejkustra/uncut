//! What the app remembers for the next time.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::app::{App, middle};
use crate::real::Place;

fn size(app: &mut App) -> (f64, f64) {
    let window = app.state()["window"].clone();
    (window[0].as_f64().unwrap(), window[1].as_f64().unwrap())
}

fn last(app: &mut App, start: &str) -> Value {
    let named = |node: &Value| {
        let name = node["name"].as_str();
        name.is_some_and(|name| name.starts_with(start))
    };
    app.tree().into_iter().rfind(named).expect(start)
}

fn press_last(app: &mut App, start: &str) {
    let node = last(app, start);
    app.click(middle(&node));
}

#[test]
fn an_export_starts_as_the_last_one_of_its_project_and_can_be_made_again() {
    let place = Place::new();
    let mut app = place.with_clip(1);
    let folder = place.path().join("Movies");
    fs::create_dir(&folder).unwrap();
    let preferences = json!({ "exportFolder": folder }).to_string();
    drop(app);
    fs::write(place.data().join("ui.json"), preferences).unwrap();

    app = place.open();
    app.press("Export");
    app.press("Custom");
    press_last(&mut app, "Codec, H.264");
    app.press("HEVC");
    app.key("cmd+return");
    app.until("exported", |app| {
        app.state()["exports"][0]["phase"] == "done"
    });
    let film = folder.join("Film.mp4");
    let first = fs::metadata(&film).unwrap().modified().unwrap();
    app.picture("export-done");
    press_last(&mut app, "More for Film.mp4");
    app.picture("export-more");
    app.press("Export again");
    app.until("exported again", |app| {
        let is_newer = fs::metadata(&film).is_ok_and(|it| it.modified().unwrap() > first);
        is_newer && app.state()["exports"][1]["phase"] == "done"
    });
    app.until("written down", |_| {
        let kept = fs::read_to_string(place.data().join("ui.json"));
        kept.is_ok_and(|kept| kept.contains("hevc"))
    });
    drop(app);

    let mut app = place.open();
    app.press("Export");
    assert!(app.says("HEVC"));
    app.key("escape");
    app.key("cmd+n");
    app.until("the sheet", |app| app.find("Create project").is_some());
    app.press("Create project");
    app.until("another project", |app| {
        app.state()["project"]["name"] == "Untitled"
    });
    app.press("Export");
    app.until("Standard", |app| app.says("30 fps, H.264"));
    app.picture("export-new-project");
}

#[test]
fn sections_and_the_side_tab_stay_as_they_were_left() {
    let place = Place::new();
    let mut app = place.with_clip(2);
    app.key("alt+2");
    assert!(app.says("Transcript"));
    let at = app.place("Record");
    app.right_click(at);
    app.picture("rail-menu");
    press_last(&mut app, "Record");
    app.until("hidden", |app| app.find("Record").is_none());
    let at = app.on_lane("V1", 20.0);
    app.click(at);
    app.key("delete");
    app.key("cmd+z");
    app.press("Inspector");
    app.press("History");
    app.until("the undone step", |app| app.says("not in the project now"));
    app.picture("history");
    app.until("written down", |_| {
        let kept = fs::read_to_string(place.data().join("ui.json"));
        kept.is_ok_and(|kept| kept.contains("Film.uncut") && kept.contains("record"))
    });
    drop(app);

    let mut app = place.open();
    assert!(app.find("Record").is_none());
    app.until("the history", |app| app.says("not in the project now"));
}

#[test]
fn a_window_with_a_project_and_one_without_keep_their_own_sizes() {
    let place = Place::new();
    let preferences = place.data().join("ui.json");
    let data = place.data();
    let mut app = App::start(&[
        "--data",
        data.to_str().unwrap(),
        "--preferences",
        preferences.to_str().unwrap(),
    ]);
    let welcome = size(&mut app);
    app.press("Continue");
    app.until("open", |app| !app.state()["project"].is_null());
    app.until("larger", |app| size(app).0 > welcome.0);
    app.resize(1200, 760);
    app.key("cmd+w");
    app.until("as before", |app| size(app) == welcome);
    app.press("Continue");
    app.until("as it was left", |app| size(app) == (1200.0, 760.0));
}

#[test]
fn a_size_of_ones_own_keeps_its_shape_and_has_a_background() {
    let place = Place::new();
    let mut app = place.open();
    app.key("cmd+n");
    app.write("Own size");
    let type_in = |app: &mut App, name: &str, words: &str| {
        app.press(name);
        app.key("cmd+a");
        app.write(words);
        app.key("return");
        app.wait();
    };
    type_in(&mut app, "Width", "1280");
    app.press("Background, #000000");
    app.picture("new-project-background");
    type_in(&mut app, "Hex", "0b1d3a");
    app.key("escape");
    app.picture("new-project-own-size");
    app.press("Keep the shape");
    type_in(&mut app, "Height", "800");
    app.press("Create project");
    app.until("made", |app| app.state()["project"]["name"] == "Own size");
    let saved = app.home().join("Movies/Own size.uncut/project.json");
    let project: Value = serde_json::from_str(&fs::read_to_string(saved).unwrap()).unwrap();
    let canvas = &project["canvas"];
    assert_eq!(
        (&canvas["width"], &canvas["height"], &canvas["background"]),
        (&json!(1280), &json!(800), &json!("#0b1d3a")),
    );
}

/// Makes a project, drops a clip into it and gives its size when the clip is there.
fn size_with_a_clip(app: &mut App, name: &str, clip: &Path) -> (Value, Value) {
    app.press("Create project");
    app.until("made", |app| app.state()["project"]["name"] == name);
    app.tell(json!({ "do": "drop", "x": 600, "y": 400, "paths": [clip] }));
    let saved = app.home().join(format!("Movies/{name}.uncut/project.json"));
    let read = || -> Value {
        let project = fs::read_to_string(&saved).unwrap_or_default();
        serde_json::from_str(&project).unwrap_or_default()
    };
    app.until("the clip", |_| read()["media"][0]["probe"].is_object());
    let canvas = read()["canvas"].take();
    (canvas["width"].clone(), canvas["height"].clone())
}

#[test]
fn the_first_clip_gives_its_shape_to_a_project_for_which_none_was_chosen() {
    let place = Place::new();
    let clip = place.clip("shot.mp4", 1);
    let mut app = place.open();
    app.key("cmd+w");
    app.until("closed", |app| app.state()["project"].is_null());
    app.key("cmd+n");
    app.write("From a clip");
    app.picture("new-project-matching");
    let size = size_with_a_clip(&mut app, "From a clip", &clip);
    assert_eq!(size, (json!(640), json!(360)));
    app.until("told", |app| {
        app.says("The project is 640 × 360 at 30 fps now, like shot.mp4")
    });
    app.picture("new-project-matched");

    app.key("cmd+n");
    let upright = "Vertical, 1080 × 1920, 30 fps";
    app.until("the sheet", |app| app.find(upright).is_some());
    app.write("Upright");
    app.press(upright);
    app.picture("new-project-vertical");
    let size = size_with_a_clip(&mut app, "Upright", &clip);
    assert_eq!(size, (json!(1080), json!(1920)));
}

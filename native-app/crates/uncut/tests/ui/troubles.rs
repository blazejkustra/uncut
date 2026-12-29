//! What shows while something is on its way, when there is nothing, and when something goes wrong.

use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::app::App;
use crate::real::named;

fn faulty(start: &str, fault: &str) -> App {
    App::start(&["--sample", start, "--fault", fault])
}

/// The state now, without waiting for what is on its way.
fn now(app: &mut App) -> Value {
    app.tell(json!({ "do": "state" }))
}

fn drop_files(app: &mut App, paths: &[&str]) {
    let viewer = app.place("Viewer");
    app.tell(json!({ "do": "drop", "x": viewer.0, "y": viewer.1, "paths": paths }));
}

fn delete(app: &mut App) {
    let title = app.state()["lanes"][0]["clips"][0].clone();
    let at = app.on_lane("V2", title["start"].as_f64().unwrap() + 30.0);
    app.click(at);
    app.key("delete");
}

fn titles(app: &mut App) -> usize {
    app.state()["lanes"][0]["clips"].as_array().unwrap().len()
}

#[test]
fn the_library_says_how_far_an_import_is() {
    let mut app = App::film();
    drop_files(&mut app, &["/tmp/a.mov", "/tmp/b.mov", "/tmp/c.wav"]);
    assert_eq!(now(&mut app)["importing"][1], 3);
    app.picture_now("library-reading");
    assert_eq!(app.state()["importing"], Value::Null);
    let library = app.place("Blue hour, 1:02");
    app.scroll(library, -400);
    assert!(app.find("c, 0:05").is_some());
}

#[test]
fn a_toast_says_that_files_are_on_their_way_until_they_are_here() {
    let mut app = App::film();
    drop_files(&mut app, &["/tmp/a.mov", "/tmp/b.mov", "/tmp/c.wav"]);
    thread::sleep(Duration::from_millis(550));
    assert_eq!(now(&mut app)["toast"], "Bringing in 3 files");
    assert_eq!(app.state()["toast"], Value::Null);
}

#[test]
fn files_that_cannot_be_read_are_named() {
    let mut app = App::film();
    drop_files(&mut app, &["/tmp/a.mov", "/tmp/notes.xyz"]);
    let toast = app.state()["toast"].clone();
    assert_eq!(
        toast,
        "notes.xyz wasn't added. It has no pictures or sound Uncut can read."
    );
    app.picture("import-left-out");
}

#[test]
fn a_message_of_a_project_that_was_left_waits_there() {
    let mut app = App::film();
    drop_files(&mut app, &["/tmp/a.mov", "/tmp/notes.xyz"]);
    let open = |app: &mut App, name: &str| {
        app.tell(json!({ "do": "menu", "menu": "File", "item": name }));
        app.until("the project", |app| app.state()["project"]["name"] == name);
    };
    open(&mut app, "Night harbour");
    thread::sleep(Duration::from_secs(2));
    assert_eq!(app.state()["toast"], Value::Null);
}

#[test]
fn an_import_that_fails_says_why_and_works_the_next_time() {
    let mut app = faulty("film", "import");
    drop_files(&mut app, &["/tmp/a.mov"]);
    let toast = app.state()["toast"].clone();
    assert!(toast.as_str().unwrap().contains("The disk is full"));
    assert_eq!(app.state()["project"]["revision"], 1);
    drop_files(&mut app, &["/tmp/a.mov"]);
    assert_eq!(app.state()["project"]["revision"], 2);
}

#[test]
fn an_edit_that_is_not_saved_can_be_tried_again() {
    let mut app = faulty("film", "save");
    let before = titles(&mut app);
    delete(&mut app);
    assert_eq!(titles(&mut app), before);
    assert!(app.says("Not saved. The disk is full."));
    app.picture("not-saved");
    app.press("Try to save again");
    assert_eq!(titles(&mut app), before - 1);
    assert_eq!(app.state()["trouble"], Value::Null);
    app.key("cmd+z");
    assert_eq!(titles(&mut app), before);
}

/// Deletes the titles that start at these frames, without waiting for an answer.
fn delete_at_once(app: &mut App, starts: &[f64]) {
    let places: Vec<_> = starts
        .iter()
        .map(|at| app.on_lane("V2", at + 30.0))
        .collect();
    for place in places {
        app.click(place);
        app.key("delete");
    }
}

#[test]
fn an_undo_waits_for_the_edits_that_are_on_their_way() {
    let mut app = faulty("film", "slow");
    let clips = app.state()["lanes"][0]["clips"].clone();
    let clips = clips.as_array().unwrap();
    let starts: Vec<f64> = clips
        .iter()
        .map(|it| it["start"].as_f64().unwrap())
        .collect();

    delete_at_once(&mut app, &starts[..1]);
    app.key("cmd+z");
    let state = now(&mut app);
    assert_eq!(state["project"]["revision"], 1);
    assert_eq!(state["toast"], Value::Null);
    let state = app.state();
    assert_eq!(state["project"]["revision"], 3);
    assert_eq!(state["lanes"][0]["clips"].as_array(), Some(clips));
    assert_eq!(state["toast"], Value::Null);

    delete_at_once(&mut app, &starts[..3]);
    for _ in 0..3 {
        app.key("cmd+z");
    }
    app.key("cmd+shift+z");
    assert_eq!(now(&mut app)["project"]["revision"], 3);
    let state = app.state();
    assert_eq!(state["project"]["revision"], 10);
    assert_eq!(state["toast"], Value::Null);
    assert_eq!(titles(&mut app), clips.len() - 1);

    app.key("cmd+z");
    delete_at_once(&mut app, &starts[..1]);
    app.key("cmd+z");
    delete_at_once(&mut app, &starts[1..2]);
    let left = app.state()["lanes"][0]["clips"].clone();
    assert_eq!(left[0], clips[0]);
    assert_eq!(left.as_array().unwrap().len(), clips.len() - 1);
}

#[test]
fn a_refused_edit_takes_the_undo_meant_for_it_along() {
    let mut app = faulty("film", "slow,save");
    let state = app.state();
    let clips = state["lanes"][0]["clips"].as_array().unwrap();
    let starts = [0, 1].map(|at| clips[at]["start"].as_f64().unwrap());
    delete_at_once(&mut app, &starts[..1]);
    app.key("cmd+z");
    delete_at_once(&mut app, &starts[1..]);
    let state = app.state();
    let left = state["lanes"][0]["clips"].as_array().unwrap();
    assert_eq!((left.len(), &left[0]), (clips.len() - 1, &clips[0]));
    let toast = state["toast"].as_str().unwrap();
    assert!(toast.contains("The disk is full"), "{toast}");
}

#[test]
fn a_broken_project_file_is_told_until_it_is_mended() {
    let mut app = faulty("film", "file");
    delete(&mut app);
    app.until("the trouble", |app| {
        let trouble = app.state()["trouble"].clone();
        trouble
            .as_str()
            .is_some_and(|why| why.contains("its duration must be a number"))
    });
    assert!(app.find("Try to save again").is_none());
    delete(&mut app);
    app.until("mended", |app| app.state()["trouble"].is_null());
}

#[test]
fn a_project_file_broken_by_another_app_gives_way_to_the_open_version() {
    let mut app = faulty("film", "file");
    delete(&mut app);
    app.press("See what is wrong with the project file");
    assert!(app.says("Another app broke this project's file"));
    app.picture("broken-while-open");
    app.press("Keep this version");
    assert_eq!(app.state()["trouble"], Value::Null);
    assert!(!app.says("Another app broke this project's file"));
}

#[test]
fn a_broken_project_says_what_is_wrong_and_opens_at_its_last_good_version() {
    let mut app = App::start(&["--fault", "broken"]);
    app.press("Continue");
    assert!(app.state()["project"].is_null());
    assert!(app.says("its duration must be a number"));
    assert!(app.says("after \"Move the title\""));
    assert!(app.find("Show in Finder").is_some());
    app.picture("broken");
    app.press("Open last good version");
    assert!(!app.state()["project"].is_null());
}

#[test]
fn a_project_whose_folder_is_gone_can_be_located() {
    let mut app = App::start(&["--fault", "open"]);
    app.press("Continue");
    assert!(app.state()["project"].is_null());
    assert!(
        app.state()["toast"]
            .as_str()
            .unwrap()
            .contains("no project")
    );
    assert!(app.find("Continue").is_none());
    assert!(app.find("Locate").is_some());
    app.picture("welcome-lost");
    let recent = named(&mut app, "Road trip teaser, ");
    app.click(recent);
    assert_eq!(app.state()["project"]["name"], "Road trip teaser");
}

#[test]
fn a_list_that_cannot_be_read_is_read_again() {
    let mut app = App::start(&["--fault", "recents"]);
    assert!(app.says("The list of projects can't be read."));
    app.picture("welcome-failed");
    app.press("Try again");
    assert!(app.find("Continue").is_some());
}

#[test]
fn slow_projects_say_that_they_are_on_their_way() {
    let mut app = App::start_now(&["--fault", "slow"]);
    app.until("looking", |app| app.says_now("Looking for your projects"));
    app.picture_now("welcome-loading");
    app.until("the list", |app| app.find("Continue").is_some());
    let at = app.place("Continue");
    app.click(at);
    assert!(now(&mut app)["project"].is_null());
    app.picture_now("welcome-opening");
    app.until("open", |app| !now(app)["project"].is_null());
}

#[test]
fn a_mac_without_projects_says_what_to_do_first() {
    let mut app = App::start(&["--sample", "new"]);
    assert!(app.says("No projects yet"));
    app.picture("welcome-new");
    drop(app);
    let mut app = App::start(&["--sample", "new", "--setup", "bare"]);
    assert!(app.find("Claude Code, Not on this Mac").is_some());
    assert!(app.find("Check again").is_some());
    app.picture("welcome-first-run");
}

#[test]
fn an_empty_project_says_what_to_do_in_every_view() {
    let mut app = App::start(&["--sample", "empty"]);
    assert!(app.says("Drop footage anywhere in the window"));
    app.picture("empty-edit");
    app.press("Mixer");
    app.press("Mixer");
    app.key("cmd+alt+1");
    app.picture("empty-chat");
    app.key("cmd+alt+3");
    app.picture("empty-timeline");
}

#[test]
fn the_library_opens_and_closes_in_the_smallest_window() {
    let mut app = App::start(&["--sample", "film", "--size", "960x600"]);
    let shown = |app: &mut App| app.state()["panels"]["library"] != 0.0;
    let before = shown(&mut app);
    let at = app.place("Library");
    app.click(at);
    assert_ne!(shown(&mut app), before);
    app.picture("library-960");
    app.click(at);
    assert_eq!(shown(&mut app), before);
}

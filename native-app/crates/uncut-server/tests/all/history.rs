//! The history of the open project, copies of projects and the list of recent ones.

use std::fs;
use std::path::Path;

use crate::support::{Connection, Server, insert_title, read_project, titles};
use serde_json::{Value, json};

fn add_titles(client: &mut Connection, ids: &[&str]) {
    for (start, id) in (0..).step_by(30).zip(ids) {
        let edit = json!({ "ops": [insert_title(id, start)], "summary": format!("Add {id}") });
        client.ok("project.edit", edit);
    }
}

fn labels(state: &Value) -> Vec<(String, bool)> {
    let entries = state["entries"].as_array().unwrap().iter();
    let label = |entry: &Value| entry["label"].as_str().unwrap().to_string();
    entries
        .map(|entry| (label(entry), entry["current"] == true))
        .collect()
}

fn dir(folder: &Path) -> Value {
    json!({ "dir": folder.display().to_string() })
}

#[test]
fn the_history_follows_every_edit_and_undo() {
    let server = Server::start();
    let mut client = server.connect();
    let stream = client.request("history.subscribe", json!({}));
    assert_eq!(client.event(stream), Value::Null);
    server.film(&mut client);
    add_titles(&mut client, &["a", "b"]);
    client.ok("project.undo", json!({}));
    let state = client.event_where(stream, |state| state["revision"] == 3);
    let whole = [("Add b".to_string(), false), ("Add a".to_string(), true)];
    assert_eq!(labels(&state)[..2], whole);
    assert_eq!(state["persistent"], true);
    let first = &state["entries"][1];
    assert_eq!(
        (&first["kind"], &first["author"]),
        (&json!("edit"), &json!("user"))
    );
    client.ok("project.close", json!({}));
    assert_eq!(client.event_where(stream, Value::is_null), Value::Null);
}

#[test]
fn an_older_version_is_shown_without_a_change_and_comes_back_as_an_edit() {
    let server = Server::start();
    let mut client = server.connect();
    let film = server.film(&mut client);
    add_titles(&mut client, &["a", "b", "c"]);
    let past = client.ok("history.preview", json!({ "revision": 1 }));
    assert_eq!(titles(&past), ["a"]);
    assert_eq!(client.ok("project.get", json!({}))["revision"], 3);
    let now = client.ok("history.jump", json!({ "revision": 1 }));
    assert_eq!(titles(&now), ["a"]);
    assert_eq!(titles(&json!({ "project": read_project(&film) })), ["a"]);
    assert_eq!(now["canUndo"], true);
    let back = client.ok("project.undo", json!({}));
    assert_eq!(titles(&back), ["a", "b", "c"]);
    let refused = client.error("history.preview", json!({ "revision": 99 }));
    assert_ne!(refused["reason"], "not-available");
}

#[test]
fn a_project_changed_by_hand_is_read_again() {
    let server = Server::start();
    let mut client = server.connect();
    let film = server.film(&mut client);
    add_titles(&mut client, &["a"]);
    let file = film.join("project.json");
    let good = fs::read_to_string(&file).unwrap();
    fs::write(
        &file,
        good.replace("\"text\": \"a\"", "\"text\": \"by hand\""),
    )
    .unwrap();
    let now = client.ok("project.reload", json!({}));
    let text = now["project"]["tracks"].to_string();
    assert!(text.contains("by hand"), "{text}");
    fs::write(&file, "{").unwrap();
    client.error("project.reload", json!({}));
    assert_eq!(titles(&client.ok("project.get", json!({}))), ["a"]);
}

#[test]
fn a_copy_for_another_shape_opens_with_its_own_history() {
    let server = Server::start();
    let mut client = server.connect();
    let film = server.film(&mut client);
    add_titles(&mut client, &["a"]);
    fs::write(film.join("brief.md"), "the brief").unwrap();
    let ops = json!([{ "op": "update_project", "set": { "name": "Day 1/2" } }]);
    client.ok("project.edit", json!({ "ops": ops }));
    let format = json!({ "format": "9:16", "width": 1080, "height": 1920 });
    let copy = client.ok("project.copy", format);
    let folder = server.work().join("Day 1-2 9x16.uncut");
    assert_eq!(copy["dir"], folder.display().to_string());
    assert_eq!(copy["project"]["name"], "Day 1-2 9x16");
    assert_eq!(
        (titles(&copy), &copy["canUndo"]),
        (vec!["a".into()], &json!(false))
    );
    assert_eq!(
        fs::read_to_string(folder.join("brief.md")).unwrap(),
        "the brief"
    );
    assert_eq!(read_project(&film)["name"], "Day 1/2");
}

#[test]
fn recent_projects_are_duplicated_renamed_and_forgotten() {
    let server = Server::start();
    let mut client = server.connect();
    let film = server.film(&mut client);
    add_titles(&mut client, &["a"]);
    client.ok("project.close", json!({}));
    let copy = client.ok("project.duplicate", dir(&film));
    let copied = server.work().join("Film copy.uncut");
    assert_eq!(copy, dir(&copied));
    let name = |name: &str| json!({ "dir": copied.display().to_string(), "name": name });
    client.ok("project.rename", name("Second film"));
    assert_eq!(read_project(&copied)["name"], "Second film");
    let names = |client: &mut Connection| {
        let recents = client.ok("recents.list", json!({}));
        let recents = recents.as_array().unwrap().iter();
        let shown = |it: &Value| {
            (
                it["name"].as_str().unwrap().to_string(),
                it["missing"] == true,
            )
        };
        recents.map(shown).collect::<Vec<_>>()
    };
    let whole = [
        ("Second film".to_string(), false),
        ("Film".to_string(), false),
    ];
    assert_eq!(names(&mut client), whole);
    fs::remove_dir_all(&copied).unwrap();
    assert_eq!(names(&mut client)[0], ("Second film".to_string(), true));
    client.ok("recents.forget", dir(&copied));
    assert_eq!(names(&mut client), [("Film".to_string(), false)]);
    assert!(film.join("project.json").exists());
}

#[test]
fn the_open_project_is_renamed_in_place() {
    let server = Server::start();
    let mut client = server.connect();
    let film = server.film(&mut client);
    let to = json!({ "dir": film.display().to_string(), "name": "Other" });
    client.ok("project.rename", to);
    let now = client.ok("project.get", json!({}));
    assert_eq!(
        (&now["project"]["name"], &now["canUndo"]),
        (&json!("Other"), &json!(true))
    );
}

#[test]
fn the_project_that_was_closed_last_comes_first_in_the_recent_ones() {
    let server = Server::start();
    let mut client = server.connect();
    let film = server.film(&mut client);
    client.ok("project.duplicate", dir(&film));
    let first = |client: &mut Connection| client.ok("recents.list", json!({}))[0]["name"].take();
    assert_eq!(first(&mut client), "Film copy");
    client.ok("project.close", json!({}));
    assert_eq!(first(&mut client), "Film");
}

//! The agent gives a film another shape, as New format does.

use std::path::Path;

use serde_json::{Value, json};

use crate::formats::{add_title, read};
use crate::real::Place;
use crate::studio::{Studio, last, ready, say, until};

fn copies(place: &Place) -> Vec<Value> {
    let folders = std::fs::read_dir(place.path()).unwrap();
    let folders = folders.map(|entry| entry.unwrap().path());
    let is_copy = |path: &Path| path != place.film() && path.join("project.json").is_file();
    let copies = folders.filter(|path| is_copy(path));
    copies.map(|path| read(&path)).collect()
}

fn is_tall(project: &Value) -> bool {
    project["canvas"]["height"] == 1920
}

#[test]
fn the_agent_makes_what_new_format_makes_here_or_as_a_copy() {
    let place = Place::new();
    add_title(&place);
    assert!(place.with_clip(4).quit());
    let change =
        |to: &str| json!({ "tool": "format_change", "args": { "format": "9:16", "where": to } });
    let plan = json!([
        [change("copy"), { "text": "There is a copy." }],
        [change("here"), { "text": "It is vertical." }],
    ]);
    let studio = Studio::at(place, &plan);
    let place = &studio.place;
    let wide = place.saved();
    let mut app = studio.open();
    ready(&mut app);

    say(&mut app, "A vertical version too");
    until(&mut app, "the end", |state| last(state)["status"] == "Done");
    let answer = studio.results()[0]["result"]["content"][0]["text"].to_string();
    assert!(answer.contains("Film 9x16"), "{answer}");
    let of_the_agent = copies(place).remove(0);
    assert!(is_tall(&of_the_agent), "{of_the_agent}");
    assert_eq!(place.saved()["tracks"], wide["tracks"]);

    say(&mut app, "Make this vertical");
    app.until("the film in its new shape", |_| is_tall(&place.saved()));
    let here = place.saved();
    assert_eq!(here["tracks"], of_the_agent["tracks"]);
    app.until("the new shape in the window", |app| {
        app.state()["canvas"]["width"] == 1080 && app.state()["chat"]["status"] == "Idle"
    });
    app.picture("agent-format");
    app.press("Undo");
    app.until("the wide film again", |_| !is_tall(&place.saved()));
    assert_eq!(place.saved()["tracks"], wide["tracks"]);

    app.press("Inspector");
    app.key("escape");
    app.key("escape");
    app.press("New format 9:16");
    app.until("the copy of the window", |app| {
        app.state()["canvas"]["width"] == 1080
    });
    let is_same = |project: &Value| project["tracks"] == here["tracks"];
    app.until("two copies alike", |_| {
        copies(place).iter().filter(|it| is_same(it)).count() == 2
    });
}

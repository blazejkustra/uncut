//! The agent gives a film another shape, as New format does.

use std::path::Path;

use serde_json::{Value, json};

use crate::app::App;
use crate::formats::{self, add_title};
use crate::marks::on_ruler;
use crate::real::Place;
use crate::studio::{Studio, edit, last, read, ready, say, title, until};

fn copies(place: &Place) -> Vec<Value> {
    let folders = std::fs::read_dir(place.path()).unwrap();
    let folders = folders.map(|entry| entry.unwrap().path());
    let is_copy = |path: &Path| path != place.film() && path.join("project.json").is_file();
    let copies = folders.filter(|path| is_copy(path));
    copies.map(|path| formats::read(&path)).collect()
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

fn in_copy(mut step: Value) -> Value {
    step["args"]["project"] = "Film 9x16".into();
    step
}

fn texts(project: &Value) -> Vec<&str> {
    let tracks = project["tracks"].as_array().unwrap().iter();
    let items = tracks.flat_map(|track| track["items"].as_array().unwrap());
    items.filter_map(|item| item["text"].as_str()).collect()
}

#[test]
fn the_agent_finishes_its_copy_while_the_user_has_it_open() {
    let place = Place::new();
    add_title(&place);
    let more = place.path().join("more.json");
    let lower = json!({ "op": "update_item", "item": "day", "set": { "text": "Day four, tall" } });
    let copy = json!({ "tool": "format_change", "args": { "format": "9:16", "where": "copy" } });
    let plan = json!([[
        copy,
        in_copy(read()),
        in_copy(edit("Name the shape", &[lower])),
        { "await": more },
        { "text": "Film 9x16 is ready." },
    ]]);
    let studio = Studio::at(place, &plan);
    let place = &studio.place;
    let wide = place.saved();
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "A vertical copy for Reels");
    until(&mut app, "an edit of the copy", |state| {
        !last(state)["copies"][0]["edits"][0].is_null()
    });

    app.press("Open Film 9x16");
    let is_copy = |app: &mut App| app.state_now()["canvas"]["width"] == 1080;
    app.until("the copy in its window", is_copy);
    app.wait();
    let ruler = on_ruler(&mut app, 30.0);
    app.right_click(ruler);
    app.press("Add a named marker…");
    app.write("Here");
    app.key("return");
    let markers = |project: &Value| project["markers"].as_array().map_or(0, Vec::len);
    app.until("the user's marker", |_| markers(&copies(place)[0]) == 1);
    let late = in_copy(edit("A second title", &[title("Late", 100)]));
    std::fs::write(&more, json!([in_copy(read()), late]).to_string()).unwrap();
    app.until("the agent's title", |_| {
        texts(&copies(place)[0]) == ["Day four, tall", "Late"]
    });
    app.wait();
    app.picture("copy-open");
    app.press("Undo");
    app.until("the title gone", |_| {
        texts(&copies(place)[0]) == ["Day four, tall"]
    });
    assert_eq!(markers(&copies(place)[0]), 1);

    app.tell(json!({ "do": "menu", "menu": "File", "item": "Close Project" }));
    app.until("the start page", |app| app.state()["project"].is_null());
    app.tell(json!({ "do": "menu", "menu": "File", "item": "Close Window" }));
    app.until("the film", |app| app.state_now()["canvas"]["width"] == 1920);
    let state = until(&mut app, "the end", |state| last(state)["status"] == "Done");
    assert_eq!(
        last(&state)["copies"][0]["edits"].as_array().unwrap().len(),
        2
    );
    assert_eq!(state["project"]["canUndo"], false);
    assert_eq!(place.saved(), wide);
    app.press("Show edits");
    app.picture("copy-card");
    assert_eq!(copies(place).len(), 1);
}

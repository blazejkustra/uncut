//! A project made over for another shape, in the app with its own service.

use std::fs;

use serde_json::{Value, json};

use crate::controls::choose;
use crate::inspector::flip;
use crate::real::Place;

pub fn read(path: &std::path::Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path.join("project.json")).unwrap()).unwrap()
}

pub fn add_title(place: &Place) {
    let mut project = place.saved();
    let tracks = project["tracks"].as_array_mut().unwrap();
    let text = tracks.iter_mut().find(|it| it["kind"] == "text").unwrap();
    text["items"] = json!([{
        "id": "day", "type": "text", "text": "Day four", "start": 0, "duration": 90,
        "style": { "size": 120 }, "transform": { "x": 200, "y": 800 },
    }]);
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();
}

#[test]
fn a_new_format_opens_a_copy_that_everything_fits_into() {
    let place = Place::new();
    add_title(&place);
    let mut app = place.with_clip(4);
    app.press("Inspector");
    app.key("escape");
    app.key("escape");
    app.picture("format-before");
    app.press("New format 9:16");
    app.until("the copy", |app| app.state()["canvas"]["width"] == 1080);
    app.picture("format-after");
    assert_eq!(place.saved()["canvas"]["width"], 1920);
    let folders = fs::read_dir(place.path()).unwrap();
    let mut copies = folders.map(|entry| entry.unwrap().path());
    let copy = copies.find(|path| *path != place.film() && path.join("project.json").is_file());
    let copy = read(&copy.expect("a copy next to the project"));
    assert_eq!(copy["canvas"]["height"], 1920);
    let tracks = copy["tracks"].as_array().unwrap();
    let items = tracks.iter().flat_map(|it| it["items"].as_array().unwrap());
    let title = items
        .into_iter()
        .find(|item| item["type"] == "text")
        .unwrap();
    assert_eq!(title["style"]["size"], 120, "as easy to read as before");
    assert_eq!(title["transform"], json!({ "x": 113, "y": 1422 }));
}

#[test]
fn captions_and_cards_are_as_easy_to_read_in_a_tall_format() {
    let place = Place::new();
    let mut project = place.saved();
    let tracks = project["tracks"].as_array_mut().unwrap();
    let text = tracks.iter_mut().find(|it| it["kind"] == "text").unwrap();
    text["items"] = json!([{
        "id": "caption", "type": "text", "start": 0, "duration": 90,
        "text": "However, there are three ways to use it on your own computer",
        "style": { "size": 46 }, "transform": { "x": 260, "y": 958, "w": 1400 },
    }]);
    tracks.insert(
        1,
        json!({ "id": "cards", "kind": "video", "name": "Cards", "items": [
        { "id": "who", "type": "component", "component": "component.lower-third",
          "start": 0, "duration": 60, "transform": { "x": 72, "y": 700 },
          "props": { "name": "Ada Lovelace", "title": "Engine room" } },
        { "id": "end", "type": "component", "component": "component.end-card",
          "start": 60, "duration": 30, "props": { "title": "Try it today", "background": "bg",
          "code": "npx @your-company/your-tool init", "url": "your-site.com" } },
    ] }),
    );
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();
    let mut app = place.with_clip(4);
    app.press("Inspector");
    app.key("escape");
    app.key("escape");
    app.press("New format 9:16");
    app.until("the copy", |app| app.state()["canvas"]["width"] == 1080);
    app.wait();
    app.key("right");
    app.key("shift+right");
    app.wait();
    app.picture("tall-caption");
    let at = app.on_lane("V2", 75.0);
    app.click(at);
    app.key("shift+right");
    for _ in 0..14 {
        app.key("right");
    }
    app.wait();
    app.picture("tall-end-card");
    assert_eq!(app.state()["item"]["props"]["size"], 1.25);
    let at = app.on_lane("V3", 30.0);
    app.click(at);
    let caption = app.state()["item"].clone();
    assert_eq!(caption["style"]["size"], 46.0, "{caption}");
    assert_eq!(caption["transform"]["w"], 936, "{caption}");
}

#[test]
fn a_big_title_is_typed_where_it_stands_and_keeps_its_words_whole() {
    let place = Place::new();
    let mut project = place.saved();
    project["canvas"] = json!({ "width": 1080, "height": 1920, "fps": 30 });
    let tracks = project["tracks"].as_array_mut().unwrap();
    let text = tracks.iter_mut().find(|it| it["kind"] == "text").unwrap();
    text["items"] = json!([{
        "id": "day", "type": "text", "text": "Your title", "start": 0, "duration": 90,
        "style": { "preset": "text.big-title" },
        "animation": { "in": { "module": "move.word-by-word", "duration": 40 } },
    }]);
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();
    let mut app = place.open();
    app.press("Inspector");
    let on_lane = app.on_lane("V2", 3.0);
    app.click(on_lane);
    let at = app.state()["onPicture"]["boxes"][0]["at"].clone();
    app.double_click(crate::app::At(
        at[0].as_f64().unwrap(),
        at[1].as_f64().unwrap(),
    ));
    app.write("INCREDIBLE [[HOUR]]");
    app.key("shift+alt+left");
    app.wait();
    app.picture("title-typed");
    app.key("return");
    let title = |place: &Place| {
        let project = place.saved();
        let tracks = project["tracks"].as_array().unwrap();
        let text = tracks.iter().find(|it| it["kind"] == "text").unwrap();
        text["items"][0].clone()
    };
    app.until("typed", |_| title(&place)["text"] == "INCREDIBLE [[HOUR]]");
    let title = title(&place);
    let size = title["style"]["size"].as_f64().expect("a size of its own");
    assert!((90.0..200.0).contains(&size), "{size}");
    assert!(title["animation"].is_object(), "the moves stay");
}

#[test]
fn a_clip_turned_in_the_picture_is_drawn_turned() {
    let place = Place::new();
    let mut app = place.with_clip(4);
    app.press("Inspector");
    let on_lane = app.on_lane("V1", 30.0);
    app.click(on_lane);
    let at = |app: &mut crate::app::App, name: &str| {
        let state = app.state();
        let place = &state["onPicture"]["handles"][name];
        crate::app::At(place[0].as_f64().unwrap(), place[1].as_f64().unwrap())
    };
    let corner = at(&mut app, "Size(Grip(1, 1))");
    app.drag(
        corner,
        crate::app::At(corner.0 - 180.0, corner.1 - 101.0),
        "",
    );
    let (top, turn) = (at(&mut app, "Size(Grip(0, -1))"), at(&mut app, "Turn"));
    app.drag(turn, crate::app::At(top.0 + 90.0, top.1 + 10.0), "");
    let turned = app.state()["item"]["transform"]["rotate"].as_f64().unwrap();
    assert!(turned.abs() > 10.0, "{turned}");
    app.picture("clip-turned");
}

#[test]
fn another_canvas_takes_things_along_unless_they_stay() {
    let place = Place::new();
    let mut app = place.open();
    app.press("Inspector");
    choose(&mut app, "Frame rate", "25 fps");
    assert_eq!(app.state()["canvas"]["fps"], 25);
    assert!(app.quit());

    add_title(&place);
    let mut app = place.open();
    let there = json!({ "x": 200, "y": 800 });
    let title = |place: &Place| {
        let project = place.saved();
        let tracks = project["tracks"].as_array().unwrap();
        let text = tracks.iter().find(|it| it["kind"] == "text").unwrap();
        text["items"][0]["transform"].clone()
    };
    let is_upright = |place: &Place| place.saved()["canvas"]["height"] == 1920;
    choose(&mut app, "Canvas", "Vertical, 1080 × 1920");
    app.until("upright", |_| is_upright(&place));
    assert_ne!(title(&place), there);
    app.until("known to the window", |app| {
        app.state()["canvas"]["height"] == 1920
    });
    app.key("cmd+z");
    app.until("as it was", |_| !is_upright(&place));
    assert_eq!(title(&place), there);
    flip(&mut app, "Keep positions");
    choose(&mut app, "Canvas", "Vertical, 1080 × 1920");
    app.until("upright again", |_| is_upright(&place));
    assert_eq!(title(&place), there);
}

//! The entries of the context menus make the edits of the TypeScript window, which
//! judge/ts/menus.ts wrote into context.json.

use std::collections::HashMap;
use std::fs;

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::real::Place;

struct Asked {
    project: Value,
    entries: Vec<Value>,
}

fn asked() -> Asked {
    let mut read: Value = serde_json::from_str(include_str!("context.json")).unwrap();
    let entries = read["entries"].take();
    Asked {
        project: read["project"].take(),
        entries: entries.as_array().unwrap().clone(),
    }
}

fn opened(place: &Place, project: &Value) -> App {
    let text = serde_json::to_string_pretty(project).unwrap();
    fs::write(place.film().join("project.json"), text).unwrap();
    let mut app = place.open();
    app.key("cmd+-");
    app.key("cmd+-");
    app
}

fn lane_of(app: &mut App, holds: impl Fn(&Value) -> bool) -> (String, Value) {
    let state = app.state();
    let mut lanes = state["lanes"].as_array().unwrap().iter();
    let lane = lanes.find(|lane| holds(lane)).unwrap().clone();
    (lane["number"].as_str().unwrap().to_string(), lane)
}

fn at_item(app: &mut App, id: &str) -> At {
    let has = |lane: &Value| {
        let clips = lane["clips"].as_array().unwrap();
        clips.iter().any(|clip| clip["id"] == id)
    };
    let (number, _) = lane_of(app, has);
    let (start, duration) = app.clip(id).unwrap();
    app.on_lane(&number, start + duration * 0.4)
}

fn at_lane(app: &mut App, id: &str, frame: f64) -> At {
    let (number, _) = lane_of(app, |lane| lane["id"] == id);
    app.on_lane(&number, frame)
}

pub fn at_ruler(app: &mut App, frame: f64) -> At {
    let ruler = middle(&app.find_role("AXSlider", "Playhead"));
    let state = app.state();
    let read = |value: &Value| value.as_f64().unwrap();
    let across = frame * read(&state["perFrame"]) - read(&state["scroll"]);
    At(read(&state["lanesAt"][0]) + across, ruler.1)
}

fn at_picture(app: &mut App, project: &Value, point: &Value) -> At {
    const INSET: f64 = 14.0;
    let view = app.find("Preview").unwrap();
    let read = |value: &Value| value.as_f64().unwrap();
    let (width, height) = (read(&view["width"]), read(&view["height"]));
    let canvas = &project["canvas"];
    let (w, h) = (read(&canvas["width"]), read(&canvas["height"]));
    let scale = ((width - 2.0 * INSET) / w).min((height - 2.0 * INSET) / h);
    let from = middle(&view);
    At(
        from.0 + (read(&point[0]) - w / 2.0) * scale,
        from.1 + (read(&point[1]) - h / 2.0) * scale,
    )
}

fn named(app: &mut App, starts: &str) -> At {
    let tree = app.tree();
    let is_it = |node: &&Value| {
        node["name"]
            .as_str()
            .is_some_and(|it| it.starts_with(starts))
    };
    middle(tree.iter().find(is_it).expect(starts))
}

fn right_place(app: &mut App, project: &Value, place: &Value) -> At {
    let id = |key: &str| place[key].as_str();
    if let Some(item) = id("item") {
        return at_item(app, item);
    }
    if let Some(track) = id("head") {
        let (number, _) = lane_of(app, |lane| lane["id"] == track);
        let lane = app.on_lane(&number, 0.0);
        return At(named(app, &format!("{number}, ")).0, lane.1);
    }
    if let Some(track) = id("lane") {
        return at_lane(app, track, place["frame"].as_f64().unwrap());
    }
    if let Some(media) = id("media") {
        return named(app, media);
    }
    if let Some(frame) = place["ruler"].as_f64() {
        return at_ruler(app, frame);
    }
    let marks = ["section", "note"].map(|key| place[key].as_str().map(|id| (key, id)));
    if let Some((key, id)) = marks.into_iter().flatten().next() {
        let marks = match key {
            "section" => &project["sections"],
            _ => &project["reviewNotes"],
        };
        let mark = marks.as_array().unwrap().iter().find(|it| it["id"] == id);
        let mark = mark.unwrap();
        let from = mark["start"].as_f64().or(mark["frame"].as_f64()).unwrap();
        let inside = mark["end"].as_f64().map_or(0.0, |end| (end - from) / 2.0);
        return at_ruler(app, from + inside);
    }
    at_picture(app, project, &place["picture"])
}

fn prepare(app: &mut App, entry: &Value) {
    app.key("escape");
    if let Some(marks) = entry["marks"].as_array() {
        let [from, to] = [0, 1].map(|it| at_ruler(app, marks[it].as_f64().unwrap()));
        app.drag(from, to, "cmd+shift");
    }
    if let Some(frame) = entry["playhead"].as_f64() {
        let at = at_ruler(app, frame);
        app.click_with(at, "cmd");
        assert_eq!(app.number("frame"), frame);
    }
    for (place, id) in entry["select"].as_array().into_iter().flatten().enumerate() {
        let at = at_item(app, id.as_str().unwrap());
        app.click_with(at, if place == 0 { "" } else { "cmd" });
    }
}

/// A menu beside with a single entry shows that entry in its place.
fn choose(app: &mut App, entry: &Value) -> Result<(), String> {
    for name in entry["choose"].as_array().unwrap() {
        let name = name.as_str().unwrap();
        let tree = app.tree();
        let is_it = |node: &&Value| {
            let called = node["name"].as_str();
            node["role"] == "AXMenuItem" && called.is_some_and(|it| it.starts_with(name))
        };
        let found = tree.iter().find(is_it);
        if found.is_none() && name == "Arrange" {
            continue;
        }
        let at = middle(found.ok_or(format!("no {name} in the menu"))?);
        app.click(at);
    }
    if app.state()["sheet"] == true {
        app.press("Remove");
    }
    if let Some(text) = entry["type"].as_str() {
        app.write(text);
        app.key("return");
    }
    Ok(())
}

/// New ids are made up, so each is called by the order in which it shows up.
fn with_plain_ids(value: &mut Value, known: &str, names: &mut HashMap<String, String>) {
    match value {
        Value::Array(all) => {
            for one in all {
                with_plain_ids(one, known, names);
            }
        }
        Value::Object(fields) => {
            for (key, value) in fields.iter_mut() {
                let is_id = matches!(key.as_str(), "id" | "link" | "group");
                match value.as_str().filter(|_| is_id) {
                    Some(id) if !known.contains(&format!("\"{id}\"")) => {
                        let next = format!("new-{}", names.len() + 1);
                        let name = names.entry(id.to_string()).or_insert(next);
                        *value = json!(name);
                    }
                    Some(_) => {}
                    None => with_plain_ids(value, known, names),
                }
            }
        }
        _ => {}
    }
}

fn plain(mut project: Value, known: &str) -> Value {
    with_plain_ids(&mut project, known, &mut HashMap::new());
    project
}

fn differences(one: &Value, other: &Value, path: String, found: &mut Vec<String>) {
    let same = |one: &Value, other: &Value| match (one.as_f64(), other.as_f64()) {
        (Some(one), Some(other)) => one == other,
        _ => one == other,
    };
    match (one, other) {
        (Value::Object(ours), Value::Object(theirs)) => {
            let mut keys: Vec<&String> = ours.keys().chain(theirs.keys()).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                differences(&one[key], &other[key], format!("{path}/{key}"), found);
            }
        }
        (Value::Array(ours), Value::Array(theirs)) if ours.len() == theirs.len() => {
            for (index, (one, other)) in ours.iter().zip(theirs).enumerate() {
                differences(one, other, format!("{path}/{index}"), found);
            }
        }
        _ if same(one, other) => {}
        _ => found.push(format!("{path}: {one} instead of {other}")),
    }
}

fn project_of(app: &mut App) -> Value {
    app.wait();
    let said = app.tell(json!({ "do": "call", "method": "project.get", "payload": {} }));
    said["answer"]["project"].clone()
}

#[test]
fn every_entry_makes_the_edit_of_the_typescript_window() {
    let place = Place::new();
    let Asked { project, entries } = asked();
    let known = project.to_string();
    let mut app = opened(&place, &project);
    let first = plain(project_of(&mut app), &known);
    let mut wrong = Vec::new();
    for entry in &entries {
        let what = entry["choose"].to_string();
        prepare(&mut app, entry);
        let at = right_place(&mut app, &project, &entry["place"]);
        app.right_click(at);
        let kind = entry["place"].as_object().unwrap().keys().next().unwrap();
        app.picture(&format!("menu-{kind}"));
        if let Err(why) = choose(&mut app, entry) {
            wrong.push(format!("{} {what}: {why}", entry["place"]));
            app.key("escape");
            app.key("escape");
            continue;
        }
        let after = plain(project_of(&mut app), &known);
        let mut found = Vec::new();
        differences(
            &after,
            &plain(entry["after"].clone(), &known),
            String::new(),
            &mut found,
        );
        if !found.is_empty() {
            wrong.push(format!("{} {what}: {found:#?}", entry["place"]));
        }
        app.key("cmd+z");
        let undone = format!("one undo takes back {what}");
        app.until(&undone, |app| plain(project_of(app), &known) == first);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn pick(app: &mut App, project: &Value, place: Value, name: &str) {
    let at = right_place(app, project, &place);
    app.right_click(at);
    choose(app, &json!({ "choose": [name] })).unwrap();
}

#[test]
fn entries_that_open_play_and_select_do_so() {
    let place = Place::new();
    let project = asked().project;
    let mut app = opened(&place, &project);

    pick(&mut app, &project, json!({ "item": "middle" }), "Nest");
    assert_eq!(app.clip("middle"), None);
    let nested = json!({ "lane": "main", "frame": 100 });
    let (_, main) = lane_of(&mut app, |lane| lane["id"] == "main");
    assert_eq!(main["clips"][1]["name"], "Sequence");
    pick(&mut app, &project, nested, "Unnest");
    let (_, main) = lane_of(&mut app, |lane| lane["id"] == "main");
    assert_eq!(main["clips"].as_array().unwrap().len(), 3);
    assert_eq!(main["clips"][1]["name"], "Coast");
    app.key("cmd+z");
    app.key("cmd+z");
    assert!(app.clip("middle").is_some());

    pick(
        &mut app,
        &project,
        json!({ "head": "titles" }),
        "Select all on this track",
    );
    assert_eq!(app.selected().len(), 4);
    let empty = json!({ "lane": "over", "frame": 150 });
    pick(&mut app, &project, empty.clone(), "Select all");
    assert!(app.selected().len() > 8);
    app.key("escape");

    let at = at_ruler(&mut app, 120.0);
    app.click_with(at, "cmd");
    pick(&mut app, &project, empty, "Split at the playhead");
    let (_, main) = lane_of(&mut app, |lane| lane["id"] == "main");
    assert_eq!(main["clips"].as_array().unwrap().len(), 4);
    app.key("cmd+z");

    pick(
        &mut app,
        &project,
        json!({ "section": "weak" }),
        "Add to chat",
    );
    let chips = app.state()["chat"]["chips"].clone();
    assert_eq!(chips.as_array().unwrap().len(), 1, "{chips}");
    app.key("escape");
    for (place, from) in [
        (json!({ "section": "weak" }), 100.0),
        (json!({ "note": "note-2" }), 175.0),
    ] {
        pick(&mut app, &project, place, "Play from here");
        let state = app.state_now();
        assert_eq!(state["playing"], true);
        app.key("k");
        let frame = app.number("frame");
        assert!(frame >= from && frame < from + 90.0, "{frame}");
    }
}

#[test]
fn replace_says_when_nothing_fits() {
    let place = Place::new();
    let mut project = asked().project;
    project["media"].as_array_mut().unwrap().truncate(1);
    for track in project["tracks"].as_array_mut().unwrap() {
        let items = track["items"].as_array_mut().unwrap();
        items.retain(|item| item["media"].is_null() || item["media"] == "coast");
    }
    let mut app = opened(&place, &project);
    let at = at_item(&mut app, "middle");
    app.right_click(at);
    let tree = app.tree();
    let entry = tree
        .iter()
        .find(|node| node["name"] == "Replace with")
        .unwrap();
    assert_eq!(
        entry["help"],
        "Unavailable. No other media of the project fits"
    );
}

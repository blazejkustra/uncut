//! Menus by keyboard, at the edges of the window, and their entries that aren't an edit.

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::real::Place;

fn entries(app: &mut App) -> Vec<Value> {
    let is_entry = |node: &Value| node["role"] == "AXMenuItem";
    app.tree().into_iter().filter(is_entry).collect()
}

fn entry(app: &mut App, name: &str) -> Value {
    let all = entries(app);
    let found = all.iter().find(|it| it["name"] == name);
    found
        .unwrap_or_else(|| panic!("no {name} in {all:#?}"))
        .clone()
}

fn pick(app: &mut App, at: At, names: &[&str]) {
    app.right_click(at);
    for name in names {
        let found = middle(&entry(app, name));
        app.click(found);
    }
    app.wait();
}

fn lit(app: &mut App) -> Option<String> {
    let all = entries(app);
    let lit = all.iter().find(|it| it["focused"] == true)?;
    lit["name"].as_str().map(str::to_string)
}

fn typed_in(app: &mut App) -> String {
    let tree = app.tree();
    let field = tree.iter().find(|it| it["focused"] == true).unwrap();
    field["value"].as_str().unwrap_or_default().to_string()
}

fn chips(app: &mut App) -> Vec<String> {
    let state = app.state();
    let chips = state["chat"]["chips"].as_array().unwrap().iter();
    chips
        .map(|it| it.as_str().unwrap_or_default().to_string())
        .collect()
}

#[test]
fn a_menu_works_without_the_pointer() {
    let mut app = App::film();
    let shot = app.on_lane("V1", 150.0);
    app.click(shot);
    let selected = app.selected();
    app.key("shift+f10");
    assert_eq!(lit(&mut app).as_deref(), Some("Add to chat"));
    app.key("end");
    assert_eq!(lit(&mut app).as_deref(), Some("Delete and close the gap"));
    app.key("down");
    assert_eq!(lit(&mut app).as_deref(), Some("Add to chat"));
    let before = entries(&mut app).len();
    app.key("home");
    app.key("s");
    app.key("h");
    assert_eq!(lit(&mut app).as_deref(), Some("Show"));
    app.key("right");
    assert_eq!(lit(&mut app).as_deref(), Some("Show in Media"));
    app.picture("menu-beside");
    app.key("left");
    assert_eq!(lit(&mut app).as_deref(), Some("Show"));
    assert_eq!(entries(&mut app).len(), before);
    app.key("escape");
    assert!(entries(&mut app).is_empty());
    assert_eq!(app.selected(), selected);

    app.key("shift+f10");
    app.key("end");
    app.key("up");
    app.key("return");
    assert_eq!(app.clip("shot-2"), None);
    assert_eq!(app.clip("shot-3"), Some((210.0, 105.0)));
}

#[test]
fn menus_stay_inside_a_small_window() {
    let mut app = App::film();
    app.resize(960, 640);
    app.wait();
    let state = app.state();
    let read = |value: &Value| value.as_f64().unwrap();
    let left = read(&state["lanesAt"][0]) + 4.0;
    let down = app.on_lane("V1", 0.0).1;
    for across in [left, 600.0, 955.0] {
        app.right_click(At(across, down));
        app.key("end");
        app.picture(&format!("menu-small-{across:.0}"));
        let all = entries(&mut app);
        assert!(all.len() > 4, "{all:?}");
        for node in all {
            let (x, y) = (read(&node["x"]), read(&node["y"]));
            let (width, height) = (read(&node["width"]), read(&node["height"]));
            assert!(x >= 0.0 && x + width <= 960.0, "{across}: {node}");
            assert!(y >= 0.0 && y + height <= 640.0, "{across}: {node}");
        }
        app.key("escape");
    }
}

#[test]
fn entries_point_the_chat_at_things_and_play_from_a_place() {
    let mut app = App::film();
    let shot = app.on_lane("V1", 150.0);
    pick(&mut app, shot, &["Add to chat"]);
    app.write("shorter");
    assert_eq!(chips(&mut app).len(), 1);
    assert_eq!(typed_in(&mut app), "shorter");

    let ruler = middle(&app.find_role("AXSlider", "Playhead"));
    let place = At(shot.0, ruler.1);
    pick(&mut app, place, &["Add this moment to chat"]);
    assert_eq!(chips(&mut app).len(), 2);
    app.key("escape");

    app.drag(At(place.0 - 60.0, place.1), place, "cmd+shift");
    let marks = app.state()["marks"].clone();
    assert!(marks[0].is_number() && marks[1].is_number(), "{marks}");
    pick(&mut app, place, &["Add In to Out to chat"]);
    assert_eq!(chips(&mut app).len(), 3);
    pick(&mut app, place, &["Clear In and Out"]);
    assert_eq!(app.state()["marks"], json!([null, null]));

    app.drag(At(place.0 - 60.0, place.1), place, "cmd+shift");
    pick(&mut app, place, &["Export In to Out…"]);
    assert_eq!(app.state()["sheet"], true);
    app.key("escape");

    pick(&mut app, place, &["Play from here"]);
    let state = app.state_now();
    assert_eq!(state["playing"], true);
    app.key("space");
    assert!(app.number("frame") >= 149.0);
}

#[test]
fn entries_find_the_media_and_copy_to_the_pointer() {
    let mut app = App::film();
    let title = app.on_lane("V2", 40.0);
    pick(&mut app, title, &["Copy"]);
    assert_eq!(app.number("copied"), 1.0);
    let end = app.number_in("/project/end");
    let empty = app.on_lane("V2", end - 2.0);
    pick(&mut app, empty, &["Paste here"]);
    let pasted = app.selected();
    assert_eq!(pasted.len(), 1);
    assert_ne!(pasted, ["title-1"]);

    let shot = app.on_lane("V1", 150.0);
    app.press("Transcript");
    pick(&mut app, shot, &["Show", "Show in Media"]);
    let tile = app.find("The coast road, 0:46");
    assert!(tile.is_some(), "the media show again");

    pick(&mut app, shot, &["Speed", "Custom…"]);
    app.write("fast");
    app.key("return");
    app.wait();
    assert!(app.says("Type a speed such as 1.5×"));
}

fn generated() -> Value {
    json!({
        "id": "made", "kind": "image", "name": "Harbour", "path": "media/harbour.svg",
        "source": {
            "module": "generate.svg", "prompt": "a small harbour at night",
            "kind": "image", "size": "1080x1080",
        },
    })
}

#[test]
fn the_prompt_of_a_generated_picture_comes_back() {
    let place = Place::new();
    let mut project = place.saved();
    let mut unsaid = generated();
    unsaid["id"] = json!("unsaid");
    unsaid["name"] = json!("Lighthouse");
    unsaid["source"].as_object_mut().unwrap().remove("prompt");
    project["media"] = json!([generated(), unsaid]);
    std::fs::write(place.film().join("project.json"), project.to_string()).unwrap();
    let mut app = place.open();
    let named = |app: &mut App, starts: &str| {
        let tree = app.tree();
        let is_it = |node: &&Value| {
            let name = node["name"].as_str();
            name.is_some_and(|it| it.starts_with(starts))
        };
        middle(tree.iter().find(is_it).expect(starts))
    };

    let at = named(&mut app, "Lighthouse");
    app.right_click(at);
    app.picture("menu-generated");
    let again = entry(&mut app, "Make again");
    let reason = again["help"].as_str().unwrap_or_default();
    assert_eq!(reason, "Unavailable. Its prompt wasn't saved");
    app.key("escape");

    let at = named(&mut app, "Harbour");
    pick(&mut app, at, &["Edit the prompt"]);
    app.picture("prompt-again");
    app.write(", with one boat");
    assert_eq!(
        typed_in(&mut app),
        "a small harbour at night, with one boat"
    );
}

//! The Inspector: every value changes the project, a drag is one step back, keys, several items.

use serde_json::{Value, json};

use crate::app::{App, At};

fn open_on(lane: &str, frame: f64) -> App {
    let mut app = App::start(&["--sample", "film", "--size", "1440x900"]);
    app.key("alt+cmd+3");
    let at = app.on_lane(lane, frame);
    app.click(at);
    app
}

fn slider(app: &mut App, name: &str) -> Value {
    let nodes = app.tree();
    let mut sliders = nodes.iter().filter(|node| node["role"] == "Slider");
    let slider = sliders.find(|node| node["name"] == name);
    slider.unwrap_or_else(|| panic!("no slider {name}")).clone()
}

/// A point of a slider, by its part of the way.
fn at(slider: &Value, part: f64) -> At {
    let read = |key: &str| slider[key].as_f64().unwrap();
    let run = read("width") - 12.0;
    At(
        read("x") + 6.0 + run * part,
        read("y") + read("height") / 2.0,
    )
}

fn pick(app: &mut App, control: &str, choice: &str) {
    app.press(control);
    app.press(choice);
}

#[test]
fn a_slider_shows_while_it_is_dragged_and_is_one_step_back() {
    let mut app = open_on("V1", 150.0);
    let before = app.state();
    let opacity = slider(&mut app, "Opacity");
    app.pull(at(&opacity, 1.0), at(&opacity, 0.5), "");
    let state = app.state();
    assert_eq!(state["shown"]["transform"]["opacity"], 0.5);
    assert_eq!(state["item"], before["item"]);
    app.picture("inspector-drag");
    app.pointer("up", at(&opacity, 0.5), 1, "");
    let state = app.state();
    assert_eq!(state["item"]["transform"]["opacity"], 0.5);
    let steps = |state: &Value| state["project"]["revision"].as_f64().unwrap();
    assert_eq!(steps(&state), steps(&before) + 1.0);
    app.key("cmd+z");
    assert_eq!(app.state()["item"], before["item"]);
}

#[test]
fn escape_gives_a_drag_up() {
    let mut app = open_on("V1", 150.0);
    let before = app.state()["item"].clone();
    let opacity = slider(&mut app, "Opacity");
    app.pull(at(&opacity, 1.0), at(&opacity, 0.3), "");
    app.key("escape");
    app.pointer("up", at(&opacity, 0.3), 1, "");
    let state = app.state();
    assert_eq!((&state["item"], &state["shown"]), (&before, &before));
}

#[test]
fn a_diamond_keys_the_value_and_a_drag_then_writes_a_key() {
    let mut app = open_on("V1", 150.0);
    app.press("Add a key for opacity");
    let keys = app.state()["item"]["keys"].clone();
    assert_eq!(keys.as_array().unwrap().len(), 1);
    assert!(app.find("Remove the key of opacity").is_some());
    for _ in 0..3 {
        app.key("shift+right");
    }
    let opacity = slider(&mut app, "Opacity");
    app.drag(at(&opacity, 1.0), at(&opacity, 0.25), "");
    let item = app.state()["item"].clone();
    let keys = item["keys"].as_array().unwrap();
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[1]["opacity"], 0.25);
    assert!(item.get("transform").is_none());
    app.picture("inspector-keys");
    app.press("Remove the key of opacity");
    assert_eq!(app.state()["item"]["keys"].as_array().unwrap().len(), 1);
}

#[test]
fn a_clip_gets_a_look_effects_and_a_ramp() {
    let mut app = open_on("V1", 150.0);
    app.press("Adjust");
    pick(&mut app, "Look, None", "Teal and orange");
    let effects = app.state()["item"]["effects"].clone();
    assert_eq!(effects[0]["params"]["look"], "teal-orange");
    let contrast = slider(&mut app, "Adjust, contrast");
    app.drag(at(&contrast, 0.5), at(&contrast, 0.75), "");
    let effects = app.state()["item"]["effects"].clone();
    assert_eq!(effects[1]["params"]["contrast"], 0.5);
    app.picture("inspector-adjust");
    app.press("Adjust");
    app.press("Add an effect");
    app.press("Vignette");
    assert_eq!(
        app.state()["item"]["effects"][2]["module"],
        "effect.vignette"
    );
    app.picture("inspector-effects");
    app.press("Remove vignette");
    assert_eq!(app.state()["item"]["effects"].as_array().unwrap().len(), 2);
    pick(&mut app, "Ramp, None", "Hero");
    let item = app.state()["item"].clone();
    assert_eq!(item["speedKeys"].as_array().unwrap().len(), 4);
    assert_ne!(item["duration"], 105);
}

#[test]
fn a_text_is_typed_styled_and_moved() {
    let mut app = open_on("V2", 160.0);
    app.press("Text");
    app.key("cmd+a");
    app.write("Evening light");
    assert_eq!(app.state()["shown"]["text"], "Evening light");
    app.key("escape");
    let state = app.state();
    assert_eq!(state["item"]["text"], "Evening light");
    pick(&mut app, "Look, Custom", "Big title");
    assert_eq!(app.state()["item"]["style"]["preset"], "big-title");
    app.press("Align centre");
    assert_eq!(app.state()["item"]["style"]["align"], "center");
    app.press("Outline");
    let switch = app.tree().into_iter();
    let mut switch = switch.filter(|node| node["name"] == "Outline" && node["role"] == "Switch");
    let place = crate::app::middle(&switch.next().unwrap());
    app.click(place);
    assert!(
        app.state()["item"]["style"]["stroke"]["width"]
            .as_f64()
            .unwrap()
            > 0.0
    );
    app.picture("inspector-text");
}

#[test]
fn a_colour_is_picked_by_hand_and_from_the_theme() {
    let mut app = open_on("V2", 160.0);
    app.press("Colour, Text");
    app.picture("colour-picker");
    app.press("Sand");
    assert_eq!(app.state()["item"]["style"]["color"], "#F5C26B");
    let hue = slider(&mut app, "Hue");
    app.drag(at(&hue, 0.2), at(&hue, 0.6), "");
    let colour = app.state()["item"]["style"]["color"].clone();
    assert_ne!(colour, "#F5C26B");
    app.key("escape");
    assert_eq!(app.state()["covered"], false);
}

#[test]
fn a_sound_has_its_volume_and_the_effects_of_its_track() {
    let mut app = open_on("A2", 200.0);
    let volume = slider(&mut app, "Volume");
    app.drag(at(&volume, 0.75), at(&volume, 0.5), "");
    assert_eq!(app.state()["item"]["gainDb"], -24);
    app.press("Compressor");
    let track = app.state()["track"].clone();
    assert_eq!(track["mixer"]["effects"][0]["module"], "audio.compressor");
    app.picture("inspector-sound");
    app.press("Compressor");
    assert_eq!(app.state()["track"]["mixer"]["effects"][0]["bypass"], true);
}

#[test]
fn several_items_change_together_and_say_when_they_differ() {
    let mut app = open_on("V1", 50.0);
    let opacity = slider(&mut app, "Opacity");
    app.drag(at(&opacity, 1.0), at(&opacity, 0.5), "");
    let next = app.on_lane("V1", 150.0);
    app.click_with(next, "cmd");
    let mixed = app.tree();
    let mixed = mixed
        .iter()
        .any(|node| node["name"] == "Opacity" && node["value"] == "Mixed");
    assert!(mixed, "the opacity of both isn't mixed");
    app.picture("inspector-several");
    let before = app.number_in("/project/revision");
    let opacity = slider(&mut app, "Opacity");
    app.drag(at(&opacity, 0.5), at(&opacity, 0.2), "");
    assert_eq!(app.number_in("/project/revision"), before + 1.0);
    for frame in [50.0, 150.0] {
        let at = app.on_lane("V1", frame);
        app.click(at);
        assert_eq!(app.state()["item"]["transform"]["opacity"], 0.2);
    }
}

#[test]
fn the_project_has_its_settings_when_nothing_is_selected() {
    let mut app = open_on("V1", 150.0);
    app.key("escape");
    app.key("escape");
    assert_eq!(app.selected(), Vec::<String>::new());
    app.picture("inspector-project");
    pick(
        &mut app,
        "Canvas, Landscape, 1920 × 1080",
        "Vertical, 1080 × 1920",
    );
    assert_eq!(
        app.state()["canvas"],
        json!({ "width": 1080, "height": 1920, "fps": 30 })
    );
    pick(&mut app, "Frame rate, 30 fps", "25 fps");
    assert_eq!(app.state()["canvas"]["fps"], 25);
}

#[test]
fn a_locked_item_shows_its_values_but_none_changes() {
    let mut app = open_on("V1", 150.0);
    let before = app.state()["item"].clone();
    app.press("Track");
    app.press("Lock");
    let opacity = slider(&mut app, "Opacity");
    app.drag(at(&opacity, 1.0), at(&opacity, 0.5), "");
    assert_eq!(app.state()["item"], before);
    app.picture("inspector-locked");
}

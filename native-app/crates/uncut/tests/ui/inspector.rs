//! The Inspector: every value changes the project, a drag is one step back, keys, several items.

use serde_json::{Value, json};

use crate::app::{App, At, middle};

fn open_on(lane: &str, frame: f64) -> App {
    let mut app = App::start(&["--sample", "film", "--size", "1440x900"]);
    app.press("Inspector");
    let at = app.on_lane(lane, frame);
    app.click(at);
    app
}

/// The control of this name and role, scrolled into sight.
pub fn control(app: &mut App, role: &str, name: &str) -> Value {
    let bottom = app.number_in("/window/1") - app.number_in("/panels/timeline") - 12.0;
    for _ in 0..40 {
        let nodes = app.tree();
        let mut found = nodes
            .iter()
            .filter(|node| node["name"] == name && node["role"] == role);
        let Some(node) = found.next() else {
            let names: Vec<&str> = nodes.iter().filter_map(|it| it["name"].as_str()).collect();
            panic!("no {role} {name:?} among {names:?}");
        };
        let middle = middle(node);
        let down = match middle.1 {
            y if y < 90.0 => 60,
            y if y > bottom => -60,
            _ => return node.clone(),
        };
        app.scroll(At(middle.0, 300.0), down);
    }
    panic!("{name} never came into sight");
}

pub fn slider(app: &mut App, name: &str) -> Value {
    control(app, "AXSlider", name)
}

pub fn press(app: &mut App, name: &str) {
    let button = control(app, "AXButton", name);
    app.click(middle(&button));
}

pub fn flip(app: &mut App, name: &str) {
    let switch = control(app, "AXCheckBox", name);
    app.click(middle(&switch));
}

/// A point of a slider, by its part of the way.
pub fn at(slider: &Value, part: f64) -> At {
    let read = |key: &str| slider[key].as_f64().unwrap();
    let run = read("width") - 12.0;
    At(
        read("x") + 6.0 + run * part,
        read("y") + read("height") / 2.0,
    )
}

/// Clicks into a number and types another.
pub fn typed(app: &mut App, name: &str, words: &str) {
    let field = control(app, "AXIncrementor", name);
    app.click(middle(&field));
    app.key("cmd+a");
    app.write(words);
    app.key("return");
}

/// In the bar over the timeline.
pub fn typed_length(app: &mut App, words: &str) {
    let field = app.find_role("AXIncrementor", "Length");
    app.click(middle(&field));
    app.key("cmd+a");
    app.write(words);
    app.key("return");
}

pub fn pick(app: &mut App, name: &str, choice: &str) {
    press(app, name);
    let entry = app.find_role("AXMenuItem", choice);
    app.click(middle(&entry));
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
fn a_number_is_dragged_by_its_name_stepped_by_arrows_and_reset() {
    let mut app = open_on("V1", 150.0);
    let opacity = |app: &mut App| app.state()["item"]["transform"]["opacity"].clone();
    let field = control(&mut app, "AXIncrementor", "Opacity");
    let name = At(824.0, middle(&field).1);
    let before = app.number_in("/project/revision");
    app.pull(name, At(name.0 - 20.0, name.1), "");
    assert_eq!(app.number_in("/project/revision"), before);
    app.pointer("up", At(name.0 - 20.0, name.1), 1, "");
    assert_eq!(opacity(&mut app), 0.9);
    assert_eq!(app.number_in("/project/revision"), before + 1.0);
    app.drag(name, At(name.0 - 10.0, name.1), "shift");
    assert_eq!(opacity(&mut app), 0.4);
    app.focus("AXIncrementor", "Opacity");
    app.key("up");
    assert_eq!(opacity(&mut app), 0.41);
    app.key("shift+down");
    assert_eq!(opacity(&mut app), 0.31);
    app.double_click(name);
    assert_eq!(opacity(&mut app), Value::Null);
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
    let mut app = open_on("V1", 50.0);
    flip(&mut app, "Add a key for opacity");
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
    flip(&mut app, "Remove the key of opacity");
    assert_eq!(app.state()["item"]["keys"].as_array().unwrap().len(), 1);
}

#[test]
fn a_clip_gets_a_look_effects_and_a_ramp() {
    let mut app = open_on("V1", 150.0);
    press(&mut app, "Adjust");
    pick(&mut app, "Look, None", "Teal and orange");
    let effects = app.state()["item"]["effects"].clone();
    assert_eq!(effects[0]["params"]["look"], "teal-orange");
    let contrast = slider(&mut app, "Contrast");
    app.drag(at(&contrast, 0.5), at(&contrast, 0.75), "");
    let effects = app.state()["item"]["effects"].clone();
    assert_eq!(effects[1]["params"]["contrast"], 0.5);
    app.picture("inspector-adjust");
    press(&mut app, "Adjust");
    press(&mut app, "Add an effect");
    app.press("Vignette");
    assert_eq!(
        app.state()["item"]["effects"][2]["module"],
        "effect.vignette"
    );
    app.picture("inspector-effects");
    press(&mut app, "Remove vignette");
    assert_eq!(app.state()["item"]["effects"].as_array().unwrap().len(), 2);
    app.unlink("V1", 150.0);
    let picture = app.on_lane("V1", 150.0);
    app.click(picture);
    pick(&mut app, "Ramp, None", "Hero");
    let item = app.state()["item"].clone();
    assert_eq!(item["speedKeys"].as_array().unwrap().len(), 4);
    assert_ne!(item["duration"], 105);
}

#[test]
fn a_text_is_typed_styled_and_moved() {
    let mut app = open_on("V2", 160.0);
    let field = control(&mut app, "AXTextArea", "Text");
    app.click(middle(&field));
    app.key("cmd+a");
    app.write("Evening light");
    assert_eq!(app.state()["shown"]["text"], "Evening light");
    app.key("escape");
    let state = app.state();
    assert_eq!(state["item"]["text"], "Evening light");
    pick(&mut app, "Look, Custom", "Big title");
    assert_eq!(app.state()["item"]["style"]["preset"], "text.big-title");
    flip(&mut app, "Align centre");
    assert_eq!(app.state()["item"]["style"]["align"], "center");
    flip(&mut app, "Outline");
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
    press(&mut app, "Colour, Text");
    app.picture("colour-picker");
    app.press("Sand");
    assert_eq!(app.state()["item"]["style"]["color"], "#F5C26B");
    let hue = app.find_role("AXSlider", "Hue");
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
    flip(&mut app, "Compressor");
    let track = app.state()["track"].clone();
    assert_eq!(track["mixer"]["effects"][0]["module"], "audio.compressor");
    app.picture("inspector-sound");
    flip(&mut app, "Compressor");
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
    app.press("Frame rate, 30 fps");
    assert!(app.find("25 fps").is_none());
    typed(&mut app, "Canvas width", "1440");
    assert_eq!(app.state()["canvas"]["width"], 1440);
    let name = control(&mut app, "AXTextArea", "Project name");
    app.click(middle(&name));
    app.key("cmd+a");
    app.write("Coast");
    app.key("return");
    assert_eq!(app.state()["project"]["name"], "Coast");
}

#[test]
fn closed_sections_stay_closed_for_the_next_item() {
    let mut app = open_on("V1", 150.0);
    press(&mut app, "Speed");
    assert!(app.find("Keep the pitch").is_none());
    let next = app.on_lane("V1", 300.0);
    app.click(next);
    assert!(app.find("Keep the pitch").is_none());
    press(&mut app, "Speed");
    assert!(app.find("Keep the pitch").is_some());
}

#[test]
fn a_clip_is_turned_aligned_and_layered_by_its_values() {
    let mut app = open_on("V1", 150.0);
    typed(&mut app, "Rotation", "30");
    typed(&mut app, "Width", "960");
    typed(&mut app, "Height", "540");
    let transform = |app: &mut App| app.state()["item"]["transform"].clone();
    assert_eq!(transform(&mut app)["rotate"], 30);
    typed(&mut app, "Rotation", "0");
    press(&mut app, "To the right edge");
    press(&mut app, "To the bottom edge");
    let now = transform(&mut app);
    assert_eq!((&now["x"], &now["y"]), (&json!(960), &json!(540)));
    app.picture("inspector-aligned");
}

#[test]
fn a_transition_has_a_kind_a_direction_and_an_end() {
    let mut app = open_on("V1", 300.0);
    let module = |app: &mut App| app.state()["item"]["transitionIn"]["module"].clone();
    assert_eq!(module(&mut app), "transition.crossfade");
    pick(&mut app, "Type, Crossfade", "Slide");
    pick(&mut app, "Direction, Left", "Up");
    assert_eq!(module(&mut app), "transition.slide-up");
    app.picture("inspector-transition");
    press(&mut app, "Remove the transition");
    assert_eq!(module(&mut app), Value::Null);
}

#[test]
fn clips_and_texts_change_together() {
    let mut app = open_on("V1", 40.0);
    let title = app.on_lane("V2", 40.0);
    app.click_with(title, "cmd");
    let before = app.number_in("/project/revision");
    let opacity = slider(&mut app, "Opacity");
    app.drag(at(&opacity, 1.0), at(&opacity, 0.5), "");
    assert_eq!(app.number_in("/project/revision"), before + 1.0);
    app.picture("inspector-mixed");
    for lane in ["V1", "V2"] {
        let place = app.on_lane(lane, 40.0);
        app.click(place);
        assert_eq!(app.state()["item"]["transform"]["opacity"], 0.5);
    }
}

#[test]
fn several_items_are_counted_and_share_their_effects() {
    let mut app = open_on("V1", 50.0);
    press(&mut app, "Add an effect");
    app.press("Blur");
    for (lane, frame) in [("V1", 150.0), ("V2", 40.0)] {
        let place = app.on_lane(lane, frame);
        app.click_with(place, "cmd");
    }
    assert!(app.says("2 clips, 1 text"));
    assert!(app.says("Blur is on 1 of 2 clips"));
    app.picture("inspector-counts");
    let before = app.number_in("/project/revision");
    typed(&mut app, "Blur, amount", "30");
    let effects = |app: &mut App, frame: f64| {
        let place = app.on_lane("V1", frame);
        app.click(place);
        app.state()["item"]["effects"].clone()
    };
    assert_eq!(effects(&mut app, 50.0)[0]["params"]["amount"], 30);
    assert_eq!(effects(&mut app, 150.0), Value::Null);
    let first = app.on_lane("V1", 50.0);
    app.click_with(first, "cmd");
    press(&mut app, "Add an effect");
    app.press("Blur");
    press(&mut app, "Remove blur");
    assert_eq!(app.number_in("/project/revision"), before + 3.0);
    press(&mut app, "Add these 2 items to the chat");
    let chips = app.state()["chat"]["chips"].clone();
    assert_eq!(chips.as_array().unwrap().len(), 2, "{chips}");
    assert_eq!(effects(&mut app, 50.0), Value::Null);
    app.picture("inspector-in-chat");
}

#[test]
fn an_effect_and_a_transition_go_to_the_chat() {
    let mut app = open_on("V1", 300.0);
    press(&mut app, "Add an effect");
    app.press("Glow");
    press(&mut app, "Add glow to the chat");
    press(&mut app, "Add the transition to the chat");
    let chips = app.state()["chat"]["chips"].clone();
    let clip = app.state()["item"]["id"].clone();
    assert!(
        chips[0].as_str().unwrap().starts_with("Glow on "),
        "{clip}: {chips}"
    );
    assert!(
        chips[1].as_str().unwrap().starts_with("Crossfade into "),
        "{chips}"
    );
    app.picture("inspector-effect-chip");
}

#[test]
fn the_selected_words_get_the_accent_and_lose_it() {
    let mut app = open_on("V2", 40.0);
    let text = |app: &mut App| app.state()["item"]["text"].as_str().unwrap().to_string();
    app.focus("AXTextArea", "Text");
    app.key("cmd+a");
    app.write("Fly the cliffs");
    app.key("shift+alt+left");
    press(&mut app, "Accent the selected words");
    assert_eq!(text(&mut app), "Fly the [[cliffs]]");
    app.picture("inspector-accent");
    press(&mut app, "Accent the selected words");
    assert_eq!(text(&mut app), "Fly the cliffs");
    app.key("escape");

    let state = app.state();
    let place = &state["onPicture"]["boxes"][0]["at"];
    let place = At(place[0].as_f64().unwrap(), place[1].as_f64().unwrap());
    app.double_click(place);
    app.key("right");
    app.key("shift+alt+left");
    let buttons = app.tree();
    let named = |node: &&Value| node["name"] == "Accent the selected words";
    let in_picture = |node: &&Value| node["x"].as_f64().unwrap() < 700.0;
    let button = buttons.iter().filter(named).find(in_picture).unwrap();
    app.click(middle(button));
    app.picture("accent-in-picture");
    assert_eq!(app.state()["onPicture"]["typing"], true);
    app.key("return");
    assert_eq!(text(&mut app), "Fly the [[cliffs]]");
}

#[test]
fn a_locked_item_shows_its_values_but_none_changes() {
    let mut app = open_on("V1", 150.0);
    let before = app.state()["item"].clone();
    press(&mut app, "Track");
    flip(&mut app, "Lock");
    let opacity = slider(&mut app, "Opacity");
    app.drag(at(&opacity, 1.0), at(&opacity, 0.5), "");
    assert_eq!(app.state()["item"], before);
    app.picture("inspector-locked");
}

#[test]
fn a_text_comes_in_loops_and_leaves_with_moves_of_its_own() {
    let mut app = open_on("V2", 160.0);
    press(&mut app, "Animation");
    pick(&mut app, "In, None", "Zoom");
    typed(&mut app, "From size", "50");
    pick(&mut app, "Zoom, Ease out", "Even");
    pick(&mut app, "Loop, None", "Pulse");
    typed(&mut app, "Grow by", "20");
    pick(&mut app, "Out, None", "Word by word");
    app.picture("inspector-animation");
    let moves = app.state()["item"]["animation"].clone();
    assert_eq!(moves["in"]["module"], "move.zoom", "{moves}");
    assert_eq!(moves["in"]["params"]["scale"], 0.5, "{moves}");
    assert_eq!(moves["in"]["params"]["ease"], "linear", "{moves}");
    assert_eq!(moves["loop"]["params"]["amount"], 0.2, "{moves}");
    assert_eq!(moves["out"]["module"], "move.word-by-word", "{moves}");
    pick(&mut app, "Loop, Pulse", "None");
    assert_eq!(app.state()["item"]["animation"]["loop"], Value::Null);
}

#[test]
fn another_kind_of_item_is_read_from_the_top_and_the_same_kind_keeps_its_place() {
    let mut app = open_on("V1", 50.0);
    let scale = |app: &mut App| app.find_role("AXSlider", "Scale")["y"].as_f64().unwrap();
    let fresh = scale(&mut app);
    let inside = middle(&app.find_role("AXSlider", "Scale"));
    app.scroll(At(inside.0, 300.0), -120);
    let scrolled = scale(&mut app);
    assert!(scrolled < fresh, "{scrolled} {fresh}");
    let next = app.on_lane("V1", 150.0);
    app.click(next);
    assert_eq!(scale(&mut app), scrolled);
    let title = app.on_lane("V2", 40.0);
    app.click(title);
    app.click(next);
    assert_eq!(scale(&mut app), fresh);
}

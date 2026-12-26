//! Every control has a name and can be reached with the keyboard.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::app::App;

const CONTROLS: [&str; 9] = [
    "AXButton",
    "AXCheckBox",
    "AXRadioGroup",
    "AXSlider",
    "AXTextField",
    "AXTextArea",
    "AXPopUpButton",
    "AXMenuButton",
    "AXIncrementor",
];

/// The window's own three buttons belong to macOS.
fn controls(tree: &[Value]) -> Vec<Value> {
    let is_control = |node: &&Value| CONTROLS.iter().any(|role| node["role"] == *role);
    tree.iter().filter(is_control).cloned().collect()
}

fn text(node: &Value, field: &str) -> String {
    node[field].as_str().unwrap_or_default().to_string()
}

/// The plus of a tile shows under the pointer. With the keyboard Return on the tile does the same.
fn is_of_a_tile(name: &str) -> bool {
    name.starts_with("Add ") && name.ends_with(" at the playhead")
}

fn check(app: &mut App) {
    let tree = app.tree();
    let controls = controls(&tree);
    assert!(controls.len() > 5);
    for control in &controls {
        assert!(!text(control, "name").is_empty(), "no name: {control}");
    }
    let mut reached = BTreeSet::new();
    for _ in 0..controls.len() * 2 + 20 {
        app.key("tab");
        let tree = app.tree();
        if let Some(focused) = tree.iter().rfind(|node| node["focused"] == true) {
            reached.insert(text(focused, "name"));
        }
    }
    let missed: Vec<String> = controls
        .iter()
        .filter(|control| !text(control, "help").starts_with("Unavailable"))
        .map(|control| text(control, "name"))
        .filter(|name| !is_of_a_tile(name))
        .filter(|name| !reached.contains(name))
        .collect();
    assert!(missed.is_empty(), "Tab never reached {missed:?}");
}

#[test]
fn the_welcome_screen_works_by_keyboard() {
    check(&mut App::start(&[]));
}

#[test]
fn the_editor_works_by_keyboard() {
    let mut app = App::film();
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    check(&mut app);
}

#[test]
fn return_on_a_tile_adds_it_at_the_playhead() {
    let mut app = App::film();
    app.key("end");
    let is_tile = |node: &Value| node["name"] == "Sunset at sea, 0:55" && node["focused"] == true;
    let mut presses = 0;
    while !app.tree().iter().any(is_tile) {
        app.key("tab");
        presses += 1;
        assert!(presses < 100);
    }
    app.key("return");
    let state = app.state();
    assert_eq!(state["lanes"][1]["clips"][6]["name"], "Sunset at sea");
}

#[test]
fn the_timeline_is_walked_with_the_arrows() {
    let mut app = App::film();
    for _ in 0..200 {
        app.key("tab");
        let tree = app.tree();
        let focused = tree.iter().rfind(|node| node["focused"] == true);
        if focused.is_some_and(|node| node["name"] == "Timeline" && node["role"] != "AXGroup") {
            break;
        }
    }
    app.key("right");
    assert_eq!(app.selected(), ["shot-1", "voice-1"]);
    app.key("right");
    assert_eq!(app.selected(), ["shot-2", "voice-2"]);
    app.key("up");
    assert_eq!(app.selected(), ["title-2"]);
}

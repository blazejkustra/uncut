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

/// The buttons of a tile show under the pointer. With the keyboard Return on the tile adds it, and
/// Control and Return open its menu.
fn is_of_a_tile(name: &str) -> bool {
    let places = [" at the playhead", " to the end of the main track"];
    let is_add = name.starts_with("Add ") && places.iter().any(|place| name.ends_with(place));
    is_add || name.starts_with("More for ")
}

/// A group with radio buttons of their own gives them the focus.
fn radios_of(tree: &[Value], group: &Value) -> Vec<String> {
    let depth = |node: &Value| node["depth"].as_u64();
    let after = tree.iter().skip_while(|node| *node != group).skip(1);
    let inside = after.take_while(|node| depth(node) > depth(group));
    let radios = inside.filter(|node| node["role"] == "AXRadioButton");
    radios.map(|node| text(node, "name")).collect()
}

fn check(app: &mut App) {
    check_page(app, 6);
}

fn check_page(app: &mut App, least: usize) {
    check_all_but(app, least, &[]);
}

fn is_same(one: &Value, other: &Value) -> bool {
    ["role", "name", "x", "y"]
        .iter()
        .all(|key| one[key] == other[key])
}

/// What lies over the window: all of it is reached, and nothing of what it covers.
fn check_over(app: &mut App, covered: &[Value]) {
    let reached = check_all_but(app, 6, covered);
    for control in covered
        .iter()
        .filter(|control| !text(control, "name").is_empty())
    {
        let name = text(control, "name");
        let is_only_covered = !controls(&app.tree())
            .iter()
            .any(|it| text(it, "name") == name && !covered.iter().any(|one| is_same(one, it)));
        assert!(
            !(is_only_covered && reached.contains(&name)),
            "Tab left for {name}"
        );
    }
}

fn check_all_but(app: &mut App, least: usize, covered: &[Value]) -> BTreeSet<String> {
    let tree = app.tree();
    let mut controls = controls(&tree);
    controls.retain(|control| !covered.iter().any(|it| is_same(it, control)));
    assert!(controls.len() >= least);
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
    let is_reached = |control: &Value| {
        reached.contains(&text(control, "name"))
            || radios_of(&tree, control)
                .iter()
                .any(|it| reached.contains(it))
    };
    let missed: Vec<String> = controls
        .iter()
        .filter(|control| !is_reached(control))
        .filter(|control| !text(control, "help").starts_with("Unavailable"))
        .map(|control| text(control, "name"))
        .filter(|name| !is_of_a_tile(name))
        .collect();
    assert!(missed.is_empty(), "Tab never reached {missed:?}");
    reached
}

#[test]
fn the_welcome_screen_works_by_keyboard() {
    check(&mut App::start(&["--sample", "welcome"]));
}

#[test]
fn the_editor_works_by_keyboard() {
    let mut app = App::film();
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    check(&mut app);
}

#[test]
fn the_mixer_and_its_panels_work_by_keyboard() {
    let mut app = App::film();
    app.press("Mixer");
    app.press("Add an effect to Voice");
    app.press("Voice preset, EQ and compressor");
    check(&mut app);
    let covered = controls(&app.tree());
    app.press("EQ on Voice");
    check_over(&mut app, &covered);
}

#[test]
fn the_export_sheet_works_by_keyboard() {
    let mut app = App::film();
    let covered = controls(&app.tree());
    app.key("cmd+e");
    check_over(&mut app, &covered);
}

#[test]
fn every_page_of_the_settings_works_by_keyboard() {
    let mut app = App::film();
    app.key("cmd+,");
    for page in ["Editing", "Agent", "Plugins", "Privacy", "Labs"] {
        app.press(page);
        check_page(&mut app, 2);
    }
}

#[test]
fn a_tile_is_added_and_opens_its_menu_from_the_keyboard() {
    let mut app = App::film();
    app.key("end");
    let is_tile = |node: &Value| node["name"] == "Sunset at sea, 0:55" && node["focused"] == true;
    let mut presses = 0;
    while !app.tree().iter().any(is_tile) {
        app.key("tab");
        presses += 1;
        assert!(presses < 100);
    }
    app.key("ctrl+return");
    assert!(app.says("Find silences and loudness"));
    app.key("escape");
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

fn focused(app: &mut App) -> String {
    let tree = app.tree();
    let node = tree.iter().rfind(|node| node["focused"] == true);
    node.map_or_else(String::new, |node| text(node, "name"))
}

/// All that Tab reaches in either direction, until it has been around twice.
fn round_trip(app: &mut App) -> BTreeSet<String> {
    let mut reached = BTreeSet::new();
    for key in ["tab", "shift+tab"] {
        for _ in 0..50 {
            app.key(key);
            reached.insert(focused(app));
        }
    }
    reached
}

#[test]
fn a_sheet_keeps_the_keyboard_until_it_closes_and_gives_it_back() {
    let mut app = App::film();
    let clip = app.on_lane("V2", 40.0);
    app.click(clip);
    app.key("delete");
    let revision = app.state()["project"]["revision"].clone();
    app.focus("AXButton", "Undo");
    let sheets = [
        ("cmd+e", "Loudness, Normal, −14 LUFS"),
        ("cmd+n", "Create project"),
    ];
    for (key, inside) in sheets {
        app.key(key);
        assert!(app.says(inside), "{key}");
        let reached = round_trip(&mut app);
        assert!(reached.contains(inside), "{key}: {reached:?}");
        for outside in ["Undo", "Library", "Play", "Timeline"] {
            assert!(
                !reached.contains(outside),
                "{key} let {outside} have the keyboard"
            );
        }
        app.key("escape");
        assert!(!app.says(inside), "{key}");
        assert_eq!(focused(&mut app), "Undo", "{key}");
    }
    assert_eq!(app.state()["project"]["revision"], revision);
}

#[test]
fn escape_closes_the_topmost_of_a_menu_over_a_sheet() {
    let mut app = App::film();
    app.key("cmd+e");
    app.press("Loudness, Normal, −14 LUFS");
    let menu = |app: &mut App| app.tree().iter().any(|node| node["role"] == "AXMenu");
    assert!(menu(&mut app));
    app.key("tab");
    app.key("escape");
    assert!(!menu(&mut app));
    assert!(app.says("Loudness, Normal, −14 LUFS"));
    app.key("escape");
    assert!(!app.says("Loudness, Normal, −14 LUFS"));
}

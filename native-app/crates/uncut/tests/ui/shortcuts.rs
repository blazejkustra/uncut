//! The keys of the keymap beyond the baseline ones, many in one sitting.

use serde_json::{Value, json};

use crate::app::App;

fn counts(app: &mut App) -> Vec<usize> {
    let state = app.state();
    let lanes = state["lanes"].as_array().unwrap();
    lanes
        .iter()
        .map(|lane| lane["clips"].as_array().unwrap().len())
        .collect()
}

fn panel(app: &mut App, name: &str) -> bool {
    app.state()["panels"][name].as_f64() > Some(0.0)
}

fn rate_after(app: &mut App, key: &str) -> f64 {
    app.key(key);
    app.state_now()["rate"].as_f64().unwrap()
}

#[test]
fn keys_play_and_move_the_playhead() {
    let mut app = App::film();
    app.key("shift+right");
    assert_eq!(app.number("frame"), 30.0);
    app.key("shift+left");
    assert_eq!(app.number("frame"), 0.0);
    let mut edits = Vec::new();
    for _ in 0..4 {
        app.key("down");
        edits.push(app.number("frame"));
    }
    assert_eq!(edits, [105.0, 210.0, 315.0, 420.0]);
    app.key("up");
    assert_eq!(app.number("frame"), 315.0);

    assert_eq!(rate_after(&mut app, "l"), 1.0);
    assert_eq!(rate_after(&mut app, "l"), 2.0);
    assert_eq!(rate_after(&mut app, "j"), -1.0);
    assert_eq!(rate_after(&mut app, "j"), -2.0);
    assert_eq!(rate_after(&mut app, "k"), 0.0);
}

#[test]
fn keys_mark_a_range_and_a_later_in_drops_an_earlier_out() {
    let mut app = App::film();
    app.key("shift+right");
    app.key("i");
    app.key("shift+right");
    app.key("o");
    assert_eq!(app.state()["marks"], json!([30.0, 60.0]));
    app.key("shift+right");
    app.key("i");
    assert_eq!(app.state()["marks"], json!([90.0, null]));
}

#[test]
fn keys_edit_the_selection_and_every_track() {
    let mut app = App::film();
    app.key("cmd+a");
    assert_eq!(app.selected().len(), 17);
    app.key("escape");
    assert!(app.selected().is_empty());

    app.key("shift+right");
    app.key("shift+cmd+k");
    assert_eq!(counts(&mut app), [5, 7, 7, 2]);
    app.key("cmd+z");

    let shot = app.on_lane("V1", 150.0);
    app.click(shot);
    app.key("shift+delete");
    assert_eq!(app.clip("shot-3"), Some((105.0, 105.0)));
    app.key("cmd+z");

    app.click(shot);
    app.key("cmd+d");
    assert_eq!(counts(&mut app), [4, 7, 7, 1]);
    app.key("cmd+z");

    let title = app.on_lane("V2", 40.0);
    app.click(title);
    app.key("cmd+c");
    assert_eq!(app.number("copied"), 1.0);
    app.key("end");
    app.key("cmd+v");
    assert_eq!(counts(&mut app)[0], 5);
    app.key("cmd+z");
    app.press("Fit the project");
    let title = app.on_lane("V2", 40.0);
    app.click(title);
    app.key("cmd+x");
    assert_eq!(app.clip("title-1"), None);
    app.key("cmd+z");
    assert_eq!(counts(&mut app), [4, 6, 6, 1]);
}

#[test]
fn keys_pick_tools_and_show_panels() {
    let mut app = App::film();
    for (key, tool) in [
        ("c", "Blade"),
        ("y", "Slip"),
        ("n", "Roll"),
        ("h", "Hand"),
        ("v", "Select"),
    ] {
        app.key(key);
        assert_eq!(app.state()["tool"], tool);
    }
    for (key, name) in [("shift+cmd+i", "inspector"), ("shift+cmd+t", "timeline")] {
        let before = panel(&mut app, name);
        app.key(key);
        assert_eq!(panel(&mut app, name), !before, "{key}");
        app.key(key);
        assert_eq!(panel(&mut app, name), before, "{key}");
    }
    app.key("shift+cmd+f");
    assert_eq!(app.state()["view"], "Chat");
    app.key("shift+cmd+f");
    assert_eq!(app.state()["view"], "Edit");

    let shot = app.on_lane("V1", 150.0);
    app.click(shot);
    app.key("cmd+l");
    let chips: Vec<Value> = app.state()["chat"]["chips"].as_array().unwrap().clone();
    assert_eq!(chips.len(), 1);
}

#[test]
fn the_mouse_selects_and_scrolls_with_keys_held() {
    let mut app = App::film();
    let first = app.on_lane("V2", 40.0);
    let second = app.on_lane("V2", 150.0);
    app.click(first);
    app.click_with(second, "shift");
    assert_eq!(app.selected(), ["title-1", "title-2"]);
    app.click_with(second, "cmd");
    assert_eq!(app.selected(), ["title-1"]);
    app.key("escape");
    assert!(app.selected().is_empty());

    app.key("cmd+=");
    app.key("home");
    let before = app.number("scroll");
    let shift = json!({ "shift": true });
    let wheel = json!({
        "do": "scroll", "x": second.0, "y": second.1, "down": -80, "held": shift,
    });
    app.tell(wheel);
    assert!(app.number("scroll") > before);
}

#[test]
fn keys_go_to_keyframes_and_to_the_list_of_shortcuts() {
    let mut app = App::start(&["--sample", "large"]);
    app.key("]");
    let first = app.number("frame");
    app.key("]");
    let second = app.number("frame");
    assert!(first > 0.0 && second > first, "{first} {second}");
    app.key("[");
    assert_eq!(app.number("frame"), first);
    app.key("shift+/");
    assert_eq!(app.state()["page"], "Shortcuts");
}

//! Moves, trims, splits and the ruler with the pointer.

use image::RgbaImage;
use serde_json::json;

use crate::app::{App, At};
use crate::context::at_ruler;

fn frames(app: &mut App, count: f64) -> f64 {
    count * app.number("perFrame")
}

#[test]
fn lanes_are_named_and_numbered_from_the_main_track() {
    let mut app = App::film();
    let state = app.state();
    let numbers: Vec<&str> = state["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|lane| lane["number"].as_str().unwrap())
        .collect();
    assert_eq!(numbers, ["V2", "V1", "A1", "A2"]);
    for name in ["Titles", "Footage", "Voice", "Music"] {
        let tree = app.tree();
        let has =
            |node: &serde_json::Value| node["name"].as_str().is_some_and(|it| it.contains(name));
        assert!(tree.iter().any(has), "{name}");
    }
}

#[test]
fn a_drag_moves_a_title_as_one_edit() {
    let mut app = App::film();
    let from = app.on_lane("V2", 40.0);
    let by = frames(&mut app, 215.0);
    app.drag(from, At(from.0 + by, from.1), "cmd");
    let (start, length) = app.clip("title-1").unwrap();
    assert!((start - 215.0).abs() <= 1.0, "{start}");
    assert_eq!(length, 99.0);
    app.key("cmd+z");
    assert_eq!(app.clip("title-1"), Some((0.0, 99.0)));
    assert_eq!(app.state()["project"]["canUndo"], false);
}

#[test]
fn a_drag_onto_a_taken_place_goes_to_the_nearest_free_one() {
    let mut app = App::film();
    let from = app.on_lane("V2", 40.0);
    let by = frames(&mut app, 520.0);
    app.drag(from, At(from.0 + by, from.1), "cmd");
    let (start, _) = app.clip("title-1").unwrap();
    let other = app.clip("title-4").unwrap();
    assert!(start + 99.0 <= other.0 || start >= other.0 + other.1);
    assert_eq!(start, 438.0);
}

#[test]
fn a_shot_dropped_past_its_neighbour_changes_the_order() {
    let mut app = App::film();
    let from = app.on_lane("V1", 50.0);
    let by = frames(&mut app, 130.0);
    app.drag(from, At(from.0 + by, from.1), "");
    assert_eq!(app.clip("shot-2"), Some((105.0, 105.0)));
    assert_eq!(app.clip("shot-1"), Some((210.0, 105.0)));
    assert_eq!(app.clip("shot-3"), Some((315.0, 105.0)));
    assert_eq!(app.clip("voice-1"), Some((210.0, 105.0)));
    assert_eq!(app.clip("voice-2"), Some((105.0, 105.0)));
}

#[test]
fn trimming_a_shot_moves_the_rest_along() {
    let mut app = App::film();
    let end = app.on_lane("V1", 105.0);
    let by = frames(&mut app, 30.0);
    let grip = At(end.0 - 3.0, end.1);
    app.pull(grip, At(grip.0 - by, grip.1), "cmd");
    app.picture("trim");
    app.pointer("up", At(grip.0 - by, grip.1), 1, "cmd");
    let (_, length) = app.clip("shot-1").unwrap();
    assert!((length - 75.0).abs() <= 1.0, "{length}");
    assert_eq!(app.clip("shot-2"), Some((length, 105.0)));
    assert_eq!(app.clip("voice-1"), Some((0.0, length)));
    assert_eq!(app.clip("voice-2"), Some((length, 105.0)));
}

#[test]
fn the_note_of_a_copy_leaves_the_name_of_the_clip_readable() {
    let mut app = App::start(&["--sample", "film", "--size", "960x600"]);
    let from = app.on_lane("A1", 40.0);
    let below = app.on_lane("A2", 40.0);
    let to = At(from.0 + 90.0, below.1 + 48.0);
    app.pull(from, to, "alt");
    app.picture("copy-at-the-bottom-960");
    app.pointer("up", to, 1, "alt");
    assert_eq!(app.state()["lanes"].as_array().unwrap().len(), 5);
}

#[test]
fn escape_gives_up_a_drag() {
    let mut app = App::film();
    let from = app.on_lane("V2", 40.0);
    app.pull(from, At(from.0 + 200.0, from.1), "");
    app.key("escape");
    app.pointer("up", At(from.0 + 200.0, from.1), 1, "");
    assert_eq!(app.clip("title-1"), Some((0.0, 99.0)));
    assert_eq!(app.state()["project"]["canUndo"], false);
}

#[test]
fn edges_stick_to_the_playhead_unless_command_is_held() {
    let mut app = App::film();
    for _ in 0..7 {
        app.key("shift+right");
    }
    assert_eq!(app.number("frame"), 210.0);
    let from = app.on_lane("V2", 40.0);
    let by = frames(&mut app, 208.0);
    let to = At(from.0 + by, from.1);
    app.pull(from, to, "");
    app.picture("snap");
    app.pointer("up", to, 1, "");
    assert_eq!(app.clip("title-1"), Some((210.0, 99.0)));
    app.key("cmd+z");
    app.drag(from, to, "cmd");
    let (start, _) = app.clip("title-1").unwrap();
    assert!((start - 208.0).abs() <= 0.6, "{start}");
}

#[test]
fn clicks_select_with_their_link_and_option_one_alone() {
    let mut app = App::film();
    let second = app.on_lane("V1", 150.0);
    app.click(second);
    assert_eq!(app.selected(), ["shot-2", "voice-2"]);
    app.click_with(second, "alt");
    assert_eq!(app.selected(), ["shot-2"]);
    let fourth = app.on_lane("V1", 350.0);
    app.click_with(fourth, "shift");
    let selected = app.selected();
    for shot in ["shot-2", "shot-3", "shot-4", "voice-3"] {
        assert!(selected.iter().any(|id| id == shot), "{shot}");
    }
    app.click_with(fourth, "cmd");
    assert!(!app.selected().iter().any(|id| id == "shot-4"));
    app.key("escape");
    assert!(app.selected().is_empty());
    app.key("cmd+a");
    assert_eq!(app.selected().len(), 17);
}

#[test]
fn a_frame_drawn_on_an_empty_lane_selects_what_it_touches() {
    let mut app = App::film();
    let from = app.on_lane("V2", 300.0);
    let to = app.on_lane("A1", 200.0);
    app.pull(from, to, "");
    app.picture("marquee");
    app.pointer("up", to, 1, "");
    let selected = app.selected();
    assert!(selected.iter().any(|id| id == "shot-3"));
    assert!(!selected.iter().any(|id| id == "shot-5"));
    assert!(!selected.iter().any(|id| id == "music-1"));
}

#[test]
fn the_blade_splits_where_it_clicks() {
    let mut app = App::film();
    app.key("c");
    assert_eq!(app.state()["tool"], "Blade");
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    let (_, length) = app.clip("shot-2").unwrap();
    assert!((length - 45.0).abs() <= 1.0, "{length}");
    let state = app.state();
    assert_eq!(state["lanes"][1]["clips"].as_array().unwrap().len(), 7);
    assert_eq!(state["lanes"][2]["clips"].as_array().unwrap().len(), 7);
}

#[test]
fn ripple_delete_closes_the_gap_and_a_gap_can_be_closed_later() {
    let mut app = App::film();
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    app.key("shift+delete");
    assert_eq!(app.clip("shot-3"), Some((105.0, 105.0)));
    assert_eq!(app.clip("voice-3"), Some((105.0, 105.0)));
    app.key("cmd+z");
    app.click(at);
    app.key("delete");
    app.click(at);
    assert_eq!(app.state()["gap"], json!({ "from": 105.0, "to": 210.0 }));
    app.picture("gap");
    app.key("delete");
    assert_eq!(app.clip("shot-3"), Some((105.0, 105.0)));
}

#[test]
fn the_ruler_scrubs_and_marks_with_shift() {
    let mut app = App::film();
    let lane = app.on_lane("V2", 200.0);
    let top = app.state()["lanesAt"][1].as_f64().unwrap();
    let ruler = At(lane.0, top - 6.0);
    app.click(ruler);
    assert!((app.number("frame") - 200.0).abs() <= 1.0);
    let by = frames(&mut app, 100.0);
    app.drag(ruler, At(ruler.0 + by, ruler.1), "");
    assert!((app.number("frame") - 300.0).abs() <= 1.0);
    app.drag(ruler, At(ruler.0 + by, ruler.1), "shift");
    let marks = app.state()["marks"].clone();
    assert!((marks[0].as_f64().unwrap() - 200.0).abs() <= 1.0);
    assert!((marks[1].as_f64().unwrap() - 300.0).abs() <= 1.0);
    let state = app.state();
    let x = state["playhead"]["x"].as_f64().unwrap();
    assert!((x - ruler.0).abs() < by + 2.0);
}

/// The first 100 points of the ruler, down to its marks, and its pixels to a point.
fn numbers(app: &mut App) -> (RgbaImage, f64) {
    let ruler = app.find_role("AXSlider", "Playhead");
    let width = app.number_in("/window/0");
    let shot = app.pixels();
    let scale = f64::from(shot.width()) / width;
    let pixels = |points: f64| (points * scale).round() as u32;
    let [x, y] = ["x", "y"].map(|name| pixels(ruler[name].as_f64().unwrap()));
    let part = image::imageops::crop_imm(&shot, x, y, pixels(100.0), pixels(16.0));
    (part.to_image(), scale)
}

fn put_playhead(app: &mut App, across: f64) {
    let frame = across / app.number("perFrame");
    let at = at_ruler(app, frame);
    app.click_with(at, "cmd");
}

#[test]
fn the_playhead_hides_no_number_of_the_ruler_beside_itself() {
    const REACH: f64 = 8.0;
    let mut app = App::film();
    put_playhead(&mut app, 400.0);
    let (before, scale) = numbers(&mut app);
    for across in [5.0, 15.0, 25.0] {
        put_playhead(&mut app, across);
        let (after, _) = numbers(&mut app);
        for (x, y, pixel) in after.enumerate_pixels() {
            let from_playhead = (f64::from(x) / scale - across).abs();
            let is_same = pixel == before.get_pixel(x, y);
            assert!(
                is_same || from_playhead < REACH,
                "{from_playhead} points beside the playhead at {across}"
            );
        }
    }
}

#[test]
fn scrolling_with_command_zooms_around_the_pointer() {
    let mut app = App::film();
    let at = app.on_lane("V1", 300.0);
    let fit = app.number("perFrame");
    let order =
        json!({ "do": "scroll", "x": at.0, "y": at.1, "down": 60, "held": { "command": true } });
    app.tell(order);
    assert!(app.number("perFrame") > fit * 1.05);
    let after = app.on_lane("V1", 300.0);
    assert!((after.0 - at.0).abs() < 1.5, "{} to {}", at.0, after.0);
    app.tell(json!({ "do": "scroll", "x": at.0, "y": at.1, "across": -80 }));
    assert!(app.number("scroll") > 0.0);
}

#[test]
fn plus_adds_a_media_at_the_end() {
    let mut app = App::film();
    app.key("end");
    let tile = app.place("Morning talk, 4:08");
    app.pointer("move", tile, 0, "");
    app.press("Add Morning talk to the end of the main track");
    let state = app.state();
    let main = state["lanes"][1]["clips"].as_array().unwrap().clone();
    assert_eq!(main.len(), 7);
    assert_eq!(main[6]["start"], 630.0);
    assert_eq!(main[6]["name"], "Morning talk");
}

#[test]
fn files_dropped_on_a_lane_are_imported_and_placed() {
    let mut app = App::film();
    let end = app.on_lane("V1", 640.0);
    app.tell(json!({ "do": "drop", "x": end.0, "y": end.1, "paths": ["/tmp/harbour.mov"] }));
    let state = app.state();
    let main = state["lanes"][1]["clips"].as_array().unwrap().clone();
    assert_eq!(main.len(), 7);
    assert_eq!(main[6]["name"], "harbour");
}

fn is_in_view(app: &mut App, start: f64) -> bool {
    let state = app.state();
    let read = |field: &str| state[field].as_f64().unwrap();
    let x = start * read("perFrame") - read("scroll");
    (0.0..1100.0).contains(&x)
}

#[test]
fn what_is_added_out_of_sight_is_scrolled_into_view() {
    let mut app = App::film();
    app.key("home");
    for _ in 0..4 {
        app.key("cmd+=");
    }
    assert!(!is_in_view(&mut app, 630.0));
    let tile = app.place("Morning talk, 4:08");
    app.pointer("move", tile, 0, "");
    app.press("Add Morning talk to the end of the main track");
    app.until("the clip", |app| is_in_view(app, 630.0));
    app.picture("added-in-view");
    app.press("Titles");
    app.press("Add title at the playhead");
    app.until("the title", |app| is_in_view(app, 0.0));
    app.picture("title-in-view");
}

//! What is carried onto the timeline: media, files and copies of items.

use serde_json::{Value, json};

use crate::app::{App, At};

fn lane(app: &mut App, number: &str) -> Vec<Value> {
    let state = app.state();
    let lanes = state["lanes"].as_array().unwrap();
    let lane = lanes.iter().find(|lane| lane["number"] == number).unwrap();
    lane["clips"].as_array().unwrap().clone()
}

/// The library's last tile is under its lower edge.
fn music_tile(app: &mut App) -> At {
    let library = app.place("Blue hour, 1:02");
    app.scroll(library, -200);
    app.place("Evening theme, 1:36")
}

fn named<'a>(clips: &'a [Value], name: &str) -> Vec<&'a Value> {
    clips.iter().filter(|clip| clip["name"] == name).collect()
}

#[test]
fn a_media_dragged_from_the_library_lands_where_its_outline_shows() {
    let mut app = App::film();
    let tile = app.place("Road, second pass, 0:39");
    let to = app.on_lane("V1", 200.0);
    app.pull(tile, to, "cmd");
    let held = app.state()["incoming"].clone();
    assert_eq!(held["ghosts"][0]["name"], "Road, second pass");
    assert_eq!(held["ghosts"][0]["lane"], 1);
    app.picture("library-drag");
    app.pointer("up", to, 1, "cmd");
    let main = lane(&mut app, "V1");
    let new = named(&main, "Road, second pass")[0].clone();
    assert_eq!(new["start"], held["ghosts"][0]["start"]);
    assert_eq!(main.len(), 7);
    assert_eq!(app.selected(), [new["id"].as_str().unwrap()]);
    assert_eq!(app.state()["incoming"], Value::Null);
    app.key("cmd+z");
    assert_eq!(lane(&mut app, "V1").len(), 6);
    assert_eq!(app.state()["project"]["canUndo"], false);
}

#[test]
fn a_dragged_media_sticks_to_edges_and_makes_a_track_below() {
    let mut app = App::film();
    let tile = music_tile(&mut app);
    let mut to = app.on_lane("A2", 212.0);
    to.1 += 40.0;
    app.pull(tile, to, "");
    let held = app.state()["incoming"].clone();
    assert_eq!(held["snapped"], 210.0);
    assert_eq!(held["ghosts"][0]["new"], true);
    app.picture("library-drag-new-track");
    app.pointer("up", to, 1, "");
    let sounds = lane(&mut app, "A3");
    assert_eq!(sounds[0]["start"], 210.0);
}

#[test]
fn escape_and_a_wrong_track_refuse_a_dragged_media() {
    let mut app = App::film();
    let tile = music_tile(&mut app);
    let to = app.on_lane("V1", 100.0);
    app.pull(tile, to, "");
    let held = app.state()["incoming"].clone();
    assert_eq!(held["problem"], "Sounds go on the sound tracks.");
    app.picture("library-drag-refused");
    app.key("escape");
    assert_eq!(app.state()["incoming"], Value::Null);
    app.pointer("up", to, 1, "");
    assert_eq!(app.state()["project"]["canUndo"], false);
}

#[test]
fn files_dropped_beside_the_timeline_join_the_media() {
    let mut app = App::film();
    let viewer = app.place("Viewer");
    let drop = json!({ "do": "drop", "x": viewer.0, "y": viewer.1,
        "paths": ["/tmp/harbour.mov", "/tmp/gulls.wav"], "hovers": true });
    app.tell(drop.clone());
    app.picture("files-over-the-window");
    let mut falls = drop;
    falls["hovers"] = json!(false);
    app.tell(falls);
    assert_eq!(app.state()["toast"], "Bringing in 2 files");
    assert!(app.find("harbour, 0:05").is_some());
    assert_eq!(lane(&mut app, "V1").len(), 6);
}

#[test]
fn files_are_taken_right_after_a_key() {
    let mut app = App::film();
    let viewer = app.place("Viewer");
    app.key("end");
    app.tell(json!({ "do": "drop", "x": viewer.0, "y": viewer.1, "paths": ["/tmp/a.mov"] }));
    assert_eq!(app.state()["toast"], "Bringing in 1 file");
}

#[test]
fn files_held_over_the_lanes_show_the_frame_they_stick_to() {
    let mut app = App::film();
    let at = app.on_lane("V1", 312.0);
    app.tell(
        json!({ "do": "drop", "x": at.0, "y": at.1, "paths": ["/tmp/a.mov"], "hovers": true }),
    );
    assert_eq!(app.state()["incoming"]["snapped"], 315.0);
}

#[test]
fn a_copied_pair_is_pasted_after_the_clip_under_the_playhead() {
    let mut app = App::film();
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    app.key("cmd+c");
    assert_eq!(app.state()["copied"], 2);
    app.key("end");
    app.key("cmd+v");
    let selected = app.selected();
    assert_eq!(selected.len(), 2);
    for id in &selected {
        assert_eq!(app.clip(id), Some((630.0, 105.0)), "{id}");
    }
    app.key("cmd+z");
    assert_eq!(lane(&mut app, "V1").len(), 6);
}

#[test]
fn cut_takes_the_items_away_in_one_edit() {
    let mut app = App::film();
    let title = app.on_lane("V2", 40.0);
    app.click(title);
    app.key("cmd+x");
    assert_eq!(app.clip("title-1"), None);
    app.key("cmd+z");
    assert_eq!(app.clip("title-1"), Some((0.0, 99.0)));
    app.key("end");
    app.key("cmd+v");
    let titles = lane(&mut app, "V2");
    assert_eq!(named(&titles, "Day four").len(), 2);
    assert_eq!(titles.last().unwrap()["start"], 630.0);
}

#[test]
fn duplicate_puts_a_copy_right_after() {
    let mut app = App::film();
    let at = app.on_lane("V1", 50.0);
    app.click(at);
    app.key("cmd+d");
    let selected = app.selected();
    assert_eq!(app.clip(&selected[0]), Some((105.0, 105.0)));
    assert_eq!(app.clip("shot-2"), Some((210.0, 105.0)));
    assert_eq!(app.clip("voice-2"), Some((210.0, 105.0)));
}

#[test]
fn a_drag_with_option_copies() {
    let mut app = App::film();
    let from = app.on_lane("V2", 40.0);
    let by = 420.0 * app.number("perFrame");
    let to = At(from.0 + by, from.1);
    app.pull(from, to, "alt");
    app.picture("copy-drag");
    app.pointer("up", to, 1, "alt");
    let titles = lane(&mut app, "V2");
    let copies = named(&titles, "Day four");
    assert_eq!(copies.len(), 2);
    assert_eq!(copies[0]["start"], 0.0);
    assert!((copies[1]["start"].as_f64().unwrap() - 420.0).abs() <= 6.0);
}

#[test]
fn several_chosen_items_move_together() {
    let mut app = App::film();
    let from = app.on_lane("V2", 300.0);
    let to = app.on_lane("V2", 580.0);
    app.drag(At(from.0, from.1), At(to.0, to.1 - 6.0), "");
    let chosen = app.selected();
    assert_eq!(chosen, ["title-3", "title-4"]);
    let grip = app.on_lane("V2", 360.0);
    let by = 60.0 * app.number("perFrame");
    app.drag(grip, At(grip.0 - by, grip.1), "cmd");
    let (third, _) = app.clip("title-3").unwrap();
    let (fourth, _) = app.clip("title-4").unwrap();
    assert!((third - 270.0).abs() <= 1.0, "{third}");
    assert_eq!(fourth - third, 207.0);
    assert_eq!(app.selected(), chosen);
    app.key("delete");
    assert_eq!(lane(&mut app, "V2").len(), 2);
}

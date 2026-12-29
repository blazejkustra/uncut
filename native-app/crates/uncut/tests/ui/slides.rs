//! Slip and Roll with their keys and their view, and taking the sound off a video.

use serde_json::{Value, json};

use crate::app::{App, At};
use crate::real::{Place, clips};
use crate::studio::rests;

/// Two shots of a six second video with footage to spare on both sides of the cut.
fn shots(place: &Place) -> App {
    let mut app = place.with_clip(6);
    for frame in [60.0, 120.0] {
        let at = app.on_lane("V1", frame);
        app.key("c");
        app.click(at);
    }
    app.key("v");
    app.wait();
    let clips = clips(&mut app, "V1");
    assert_eq!(clips.len(), 3, "{clips:?}");
    app
}

fn part(app: &mut App, index: usize) -> (f64, f64, f64) {
    let clip = &clips(app, "V1")[index];
    let number = |field: &str| clip[field].as_f64().unwrap_or(0.0);
    (number("start"), number("duration"), number("in"))
}

fn revision(app: &mut App) -> f64 {
    app.number_in("/project/revision")
}

#[test]
fn slip_moves_the_footage_inside_its_place() {
    let place = Place::new();
    let mut app = shots(&place);
    let before = revision(&mut app);
    app.key("y");
    let from = app.on_lane("V1", 90.0);
    let to = app.on_lane("V1", 70.0);
    app.pull(from, to, "");
    app.until("both edges", |app| {
        app.state()["stills"].as_array().is_some()
    });
    app.picture("slip-drag");
    app.pointer("up", to, 1, "");
    app.wait();
    let (start, duration, source) = part(&mut app, 1);
    assert_eq!((start, duration), (60.0, 60.0));
    assert!(source > 75.0, "{source}");
    assert_eq!(revision(&mut app), before + 1.0);
    app.key("cmd+z");
    assert_eq!(part(&mut app, 1), (60.0, 60.0, 60.0));
    app.key("v");
}

#[test]
fn roll_moves_only_the_cut() {
    let place = Place::new();
    let mut app = shots(&place);
    app.key("n");
    let from = app.on_lane("V1", 119.0);
    let to = app.on_lane("V1", 104.0);
    app.pull(from, to, "");
    app.picture("roll-drag");
    app.pointer("up", to, 1, "");
    app.wait();
    let (middle, last) = (part(&mut app, 1), part(&mut app, 2));
    assert!(middle.1 < 50.0, "{middle:?}");
    assert_eq!(middle.0 + middle.1, last.0);
    assert_eq!(last.0 + last.1, 180.0, "the end stays");
    app.key("cmd+z");
    assert_eq!(part(&mut app, 1).1, 60.0);
}

#[test]
fn a_double_click_opens_the_slip_view_which_works_from_the_keyboard() {
    let place = Place::new();
    let mut app = shots(&place);
    let at = app.on_lane("V1", 90.0);
    app.double_click(at);
    app.until("the view", |app| !app.state()["slip"].is_null());
    app.picture("slip-view");
    let before = revision(&mut app);
    app.key("right");
    app.key("right");
    app.key("return");
    app.until("closed", |app| app.state()["slip"].is_null());
    assert_eq!(revision(&mut app), before + 1.0);
    let moved = part(&mut app, 1).2;
    assert_eq!((moved - 60.0).abs(), 2.0);
    app.double_click(at);
    app.key("right");
    app.key("escape");
    app.until("closed", |app| app.state()["slip"].is_null());
    assert_eq!(revision(&mut app), before + 1.0);
    rests(&mut app);
}

/// An imported video has its sound beside it, so this puts it back into the clip.
fn sound_inside(app: &mut App) {
    app.unlink("V1", 30.0);
    let id = |app: &mut App, lane: &str| clips(app, lane)[0]["id"].clone();
    let (video, sound) = (id(app, "V1"), id(app, "A1"));
    let ops = json!([
        { "op": "delete_item", "item": sound },
        { "op": "update_item", "item": video, "set": { "mute": null } },
    ]);
    app.tell(json!({ "do": "call", "method": "project.edit", "payload": { "ops": ops } }));
    app.until("no sound beside it", |app| clips(app, "A1").is_empty());
}

#[test]
fn the_sound_is_taken_off_a_video_once() {
    let place = Place::new();
    let mut app = place.with_clip(3);
    sound_inside(&mut app);
    let at = app.on_lane("V1", 30.0);
    app.right_click(at);
    app.press("Detach audio");
    app.until("a sound of its own", |app| clips(app, "A1").len() == 1);
    app.picture("detached");
    let saved = place.saved();
    let tracks = saved["tracks"].as_array().unwrap();
    let items = tracks.iter().flat_map(|it| it["items"].as_array().unwrap());
    let items: Vec<&Value> = items.collect();
    assert_eq!(items.len(), 2);
    app.key("cmd+z");
    app.until("one again", |app| clips(app, "A1").is_empty());
}

#[test]
fn a_held_tool_key_gives_the_old_tool_back() {
    let place = Place::new();
    let mut app = shots(&place);
    let tool = |app: &mut App| app.state()["tool"].as_str().unwrap().to_string();
    app.key("y");
    assert_eq!(tool(&mut app), "Slip");
    app.key("n");
    assert_eq!(tool(&mut app), "Roll");
    app.key("v");
    assert_eq!(tool(&mut app), "Select");
    let nowhere = At(0.0, 0.0);
    assert_ne!(app.on_lane("V1", 10.0), nowhere);
}

/// Twice the speed for the first shot, from the inspector.
fn quicken(app: &mut App) {
    let first = app.on_lane("V1", 30.0);
    app.click(first);
    while !app.tree().iter().any(|it| it["name"] == "Usual speeds") {
        app.scroll(At(first.0.max(1300.0), 300.0), -60);
    }
    let faster = |app: &mut App| {
        let speeds = app.place("Usual speeds");
        app.click(speeds);
        app.find("2×").is_some()
    };
    app.until("the speeds", faster);
    app.press("2×");
    app.wait();
}

/// The first title fills the first shot. At half its length the next title would run into it, and
/// then all of them stay.
fn make_room(app: &mut App) {
    let title = app.on_lane("V2", 30.0);
    app.click(title);
    app.key("delete");
    app.until("no first title", |app| {
        clips(app, "V2")[0]["start"].as_f64() > Some(100.0)
    });
}

#[test]
fn titles_follow_a_new_speed_only_while_selection_is_linked() {
    let mut app = App::start(&["--sample", "film", "--size", "1440x900"]);
    app.press("Inspector");
    make_room(&mut app);
    let last = |app: &mut App, lane: &str| clips(app, lane).last().unwrap()["start"].clone();
    let (title, shot) = (last(&mut app, "V2"), last(&mut app, "V1"));
    quicken(&mut app);
    let by = |now: &Value, before: &Value| before.as_f64().unwrap() - now.as_f64().unwrap();
    let moved = by(&last(&mut app, "V1"), &shot);
    assert!(moved > 10.0, "{moved}");
    assert_eq!(by(&last(&mut app, "V2"), &title), moved);
    app.key("cmd+z");
    app.press("Linked selection");
    quicken(&mut app);
    assert_eq!(by(&last(&mut app, "V1"), &shot), moved);
    assert_eq!(last(&mut app, "V2"), title);
}

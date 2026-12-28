//! Transitions on the cuts of the main track, and the volume line of a sound.

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::effects::show_group;
use crate::real::{Place, clips, import};

fn transition(app: &mut App, clip: usize) -> Value {
    clips(app, "V1")[clip]["transition"].clone()
}

#[test]
fn a_transition_is_chosen_stretched_changed_and_removed() {
    let mut app = App::film();
    let cut = clips(&mut app, "V1")[2]["start"].as_f64().unwrap();
    let there = json!(["transition.crossfade", 18.0]);
    assert_eq!(transition(&mut app, 2), there);

    let middle = app.on_lane("V1", cut);
    app.click(middle);
    assert_eq!(app.state()["cut"], "shot-3");
    app.picture("cut-chosen");

    let edge = app.on_lane("V1", cut + 9.0);
    let further = app.on_lane("V1", cut + 15.0);
    app.drag(At(edge.0 - 2.0, edge.1), At(further.0 - 2.0, further.1), "");
    app.wait();
    let longer = transition(&mut app, 2)[1].as_f64().unwrap();
    assert!(longer > 24.0, "{longer}");

    app.right_click(middle);
    app.press("Transition, Crossfade");
    app.press("Dip to black");
    app.wait();
    assert_eq!(
        transition(&mut app, 2),
        json!(["transition.dip-to-black", longer])
    );

    app.click(middle);
    app.key("delete");
    app.wait();
    assert!(transition(&mut app, 2).is_null());
    assert_eq!(clips(&mut app, "V1").len(), 6, "the clips stay");

    app.click(middle);
    app.press("Transition, No transition");
    app.press("Wipe");
    app.wait();
    assert_eq!(transition(&mut app, 2)[0], "transition.wipe");
}

fn gain(app: &mut App) -> Value {
    app.state()["item"]["gainDb"].clone()
}

#[test]
fn the_volume_line_moves_and_takes_keys() {
    let mut app = App::film();
    let at = app.on_lane("A2", 300.0);
    app.click(at);
    assert_eq!(gain(&mut app), -6.0);
    let state = app.state();
    let top = state["lanesTop"][3][0].as_f64().unwrap();
    let height = state["lanesTop"][3][1].as_f64().unwrap();
    let down = state["lanesAt"][1].as_f64().unwrap() + top - state["scrollDown"].as_f64().unwrap();
    let line = (20..height as i32 - 4).find(|y| {
        let from = At(at.0, down + f64::from(*y));
        app.pull(from, At(from.0, from.1 + 6.0), "");
        app.picture_now("volume-line");
        app.pointer("up", At(from.0, from.1 + 6.0), 1, "");
        gain(&mut app) != -6.0
    });
    assert!(line.is_some(), "nothing took hold of the line");
    assert!(gain(&mut app).as_f64().unwrap() < -6.0);
    app.key("cmd+z");
    app.wait();
    assert_eq!(gain(&mut app), -6.0);

    let line = At(at.0, down + f64::from(line.unwrap()));
    app.click(line);
    app.wait();
    assert!(app.state()["item"]["gainKeys"].is_null());
    app.click_with(line, "alt");
    app.wait();
    assert!(!app.state()["item"]["gainKeys"].is_null());
}

#[test]
fn a_track_has_its_volume_in_its_head() {
    let mut app = App::film();
    let slider = app.place("Volume of Music");
    app.drag(slider, At(slider.0 - 20.0, slider.1), "");
    app.wait();
    let project = app.state();
    let at = app.on_lane("A2", 300.0);
    app.click(at);
    let gain = app.state()["track"]["mixer"]["gainDb"].as_f64();
    assert!(
        gain.is_some_and(|gain| gain < 0.0),
        "{gain:?} in {}",
        project["project"]
    );
}

#[test]
fn the_preview_skims_without_moving_the_playhead() {
    let mut app = App::film();
    let start = app.number("frame");
    let at = app.on_lane("V1", 300.0);
    app.pointer("move", at, 0, "");
    app.until("the frame under the pointer", |app| {
        let skimmed = app.state()["skimmed"].as_f64();
        skimmed.is_some_and(|frame| (frame - 300.0).abs() < 2.0)
    });
    assert_eq!(app.number("frame"), start);
    app.picture("skimming");
    app.pointer("move", At(at.0, 200.0), 0, "");
    assert!(app.state()["skimmed"].is_null());
    app.pointer("move", at, 0, "");
    app.key("space");
    app.until("playing from there", |app| {
        let state = app.state_now();
        state["playing"] == true && state["frame"].as_f64().unwrap() >= 298.0
    });
}

#[test]
fn a_sound_that_slid_comes_back_into_sync_and_a_clip_goes_faster() {
    let mut app = App::film();
    let start = |app: &mut App, lane: &str| clips(app, lane)[5]["start"].clone();
    let voice = app.on_lane("A1", 560.0);
    app.press("Linked selection");
    app.drag(voice, At(voice.0 + 12.0, voice.1), "");
    app.press("Linked selection");
    app.wait();
    assert_ne!(start(&mut app, "A1"), start(&mut app, "V1"));
    let clip = app.on_lane("V1", 560.0);
    app.right_click(clip);
    app.press("Move into sync (-6f)");
    app.wait();
    assert_eq!(start(&mut app, "A1"), start(&mut app, "V1"));

    let length = |app: &mut App| clips(app, "V1")[5]["duration"].as_f64().unwrap();
    let before = length(&mut app);
    app.right_click(clip);
    let speed = middle(&app.find_role("AXMenuItem", "Speed"));
    app.click(speed);
    app.press("2×");
    app.wait();
    assert_eq!(length(&mut app), (before / 2.0).round());
}

#[test]
fn a_transition_dropped_where_footage_is_missing_offers_to_trim_that_cut() {
    let place = Place::new();
    let mut app = place.with_clip(6);
    import(&mut app, &[&place.clip("other.mp4", 3)]);
    app.press("Add other.mp4 to the end of the main track");
    app.until("both", |app| clips(app, "V1").len() == 2);
    app.press("Fit the project");
    app.key("c");
    let middle = app.on_lane("V1", 90.0);
    app.click(middle);
    app.until("the cut", |app| clips(app, "V1").len() == 3);
    app.key("v");
    app.click(middle);
    app.press("Effects");
    show_group(&mut app, "All effects", "Transitions");
    app.press("Dip to black");
    app.until("the first one", |app| !transition(app, 1).is_null());
    let first = transition(&mut app, 1);

    let bare = clips(&mut app, "V1")[2]["start"].as_f64().unwrap();
    let bare = app.on_lane("V1", bare);
    let tile = app.place("Crossfade");
    app.pull(tile, bare, "");
    app.picture_now("cut-bare-drag");
    app.pointer("up", bare, 1, "");
    app.until("the offer", |app| app.find("Trim to fit").is_some());
    app.picture("cut-bare");
    assert_eq!(transition(&mut app, 1), first);
    assert!(transition(&mut app, 2).is_null());
    app.press("Trim to fit");
    app.until("the transition", |app| {
        transition(app, 2)[0] == "transition.crossfade"
    });
    assert_eq!(transition(&mut app, 1), first);
}

#[test]
fn a_clip_a_few_pixels_wide_can_be_chosen_and_removed() {
    let mut app = App::film();
    app.key("c");
    for frame in [150.0, 153.0, 156.0] {
        let at = app.on_lane("V1", frame);
        app.click_with(at, "cmd");
    }
    app.key("v");
    let before = clips(&mut app, "V1");
    let narrow = before[2].clone();
    let width = narrow["duration"].as_f64().unwrap() * app.number("perFrame");
    assert!(width < 8.0, "{width}");
    let at = app.on_lane("V1", narrow["start"].as_f64().unwrap() + 1.5);
    app.click(at);
    app.picture("cut-narrow");
    assert_eq!(
        app.selected().first().map(String::as_str),
        narrow["id"].as_str()
    );
    app.key("shift+delete");
    assert_eq!(clips(&mut app, "V1").len(), before.len() - 1);
}

#[test]
fn the_blade_sticks_to_the_playhead_while_snapping_is_on() {
    let mut app = App::film();
    let ruler = app.state()["lanesAt"][1].as_f64().unwrap() - 6.0;
    let playhead = app.on_lane("V1", 150.0);
    app.click(At(playhead.0, ruler));
    let playhead = app.number("frame").floor();
    app.key("c");
    let near = app.on_lane("V1", playhead + 2.0);
    app.pointer("move", near, 0, "");
    app.picture("blade-snaps");
    app.click_with(near, "cmd");
    assert_eq!(clips(&mut app, "V1")[2]["start"], playhead + 2.0);
    app.key("cmd+z");
    app.click(near);
    assert_eq!(clips(&mut app, "V1")[2]["start"], playhead);
}

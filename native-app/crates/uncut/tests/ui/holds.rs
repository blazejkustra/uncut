//! What a click on a sound, a locked track and a deletion hold on to, and what the window says.

use serde_json::Value;

use crate::app::{App, At, middle};
use crate::context::at_ruler;
use crate::edits::{drop_on, edit, film};
use crate::real::{Place, clips, make, named};

/// The volume line of a sound at 0 dB.
fn on_line(app: &mut App, frame: f64) -> At {
    let at = app.on_lane("A1", frame);
    At(at.0, at.1 - 8.0)
}

type Step = (&'static str, fn(&mut App));

fn items(place: &Place, kind: &str) -> Vec<Value> {
    let project = place.saved();
    let tracks = project["tracks"].as_array().unwrap().iter();
    let tracks = tracks.filter(|track| track["kind"] == kind);
    let items = tracks.flat_map(|track| track["items"].as_array().unwrap().clone());
    items.collect()
}

fn set_length(app: &mut App, seconds: &str) {
    let field = app.find_role("AXIncrementor", "Length");
    app.click(middle(&field));
    app.write(seconds);
    app.key("return");
}

fn choose(app: &mut App, names: &[&str]) {
    for name in names {
        let item = middle(&app.find_role("AXMenuItem", name));
        app.click(item);
    }
}

fn toast(app: &mut App) -> String {
    app.state()["toast"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn a_click_only_selects_a_sound_and_its_keys_never_hold_its_length() {
    let place = Place::new();
    let mut app = film(&place);
    let before = place.saved();
    let line = on_line(&mut app, 160.0);
    app.click(line);
    app.wait();
    assert_eq!(app.selected().len(), 2);
    app.click(line);
    app.wait();
    assert_eq!(place.saved(), before);
    edit(&mut app, &place, |app| {
        app.drag(line, At(line.0, line.1 + 12.0), "")
    });
    let gain = items(&place, "audio")[1]["gainDb"].as_f64().unwrap();
    assert!(gain < 0.0, "{gain}");
    app.key("cmd+z");
    app.until("no volume", |_| place.saved() == before);
    edit(&mut app, &place, |app| app.click_with(line, "alt"));
    let key = items(&place, "audio")[1]["gainKeys"][0]["frame"].as_f64();
    assert!((key.unwrap() - 70.0).abs() < 4.0, "{key:?}");
    app.picture("volume-key");
    edit(&mut app, &place, |app| set_length(app, "1"));
    let sound = &items(&place, "audio")[1];
    assert_eq!(sound["duration"], 30);
    assert_eq!(sound["gainKeys"][0]["frame"], 30, "{sound}");
}

#[test]
fn a_locked_sound_track_keeps_the_pictures_on_their_sound() {
    let place = Place::new();
    let mut app = film(&place);
    let head = app.place("A1, Audio");
    app.right_click(head);
    choose(&mut app, &["Lock"]);
    app.wait();
    let before = place.saved();
    let steps: [Step; 6] = [
        ("speed", |app| {
            let at = app.on_lane("V1", 30.0);
            app.click(at);
            app.right_click(at);
            choose(app, &["Speed", "2×"]);
        }),
        ("length", |app| {
            let at = app.on_lane("V1", 30.0);
            app.click(at);
            set_length(app, "2");
        }),
        ("insert", |app| {
            let tile = named(app, "take-3.mp4, ");
            let to = app.on_lane("V1", 5.0);
            app.drag(tile, to, "");
        }),
        ("start", |app| {
            let at = app.on_lane("V1", 90.0);
            app.drag(At(at.0 + 2.0, at.1), At(at.0 + 40.0, at.1), "");
        }),
        ("end", |app| {
            let at = app.on_lane("V1", 90.0);
            app.drag(At(at.0 - 2.0, at.1), At(at.0 - 40.0, at.1), "");
        }),
        ("order", |app| {
            let (from, to) = (app.on_lane("V1", 30.0), app.on_lane("V1", 400.0));
            app.drag(from, to, "");
        }),
    ];
    for (name, step) in steps {
        step(&mut app);
        app.wait();
        assert_eq!(place.saved(), before, "{name}");
        assert!(toast(&mut app).contains("Audio track is locked"), "{name}");
        app.key("escape");
    }
    app.picture("locked-sound");
    let end = app.on_lane("V1", 449.0);
    edit(&mut app, &place, |app| {
        app.drag(end, At(end.0 - 60.0, end.1), "")
    });
}

#[test]
fn what_stood_over_a_deleted_clip_goes_too_on_a_press_and_the_message_with_the_undo() {
    let place = Place::new();
    let mut app = film(&place);
    let ruler = at_ruler(&mut app, 100.0);
    app.click(ruler);
    app.press("Titles");
    app.press("Add title at the playhead");
    app.until("a title", |_| items(&place, "text").len() == 1);
    app.press("Media");
    let delete = |app: &mut App| {
        let at = app.on_lane("V1", 200.0);
        app.click(at);
        app.key("shift+delete");
        app.until("a word about it", |app| {
            toast(app) == "1 item over the deleted clip stayed."
        });
    };
    let before = place.saved();
    delete(&mut app);
    app.key("cmd+z");
    app.until("undone", |_| place.saved() == before);
    assert_eq!(toast(&mut app), "");
    delete(&mut app);
    app.picture("delete-it-too");
    let deleted = place.saved();
    app.press("Delete it too");
    app.until("no title", |_| items(&place, "text").is_empty());
    app.wait();
    assert_eq!(toast(&mut app), "");
    app.key("cmd+z");
    app.until("one step", |_| place.saved() == deleted);
}

#[test]
fn one_side_picked_with_option_is_moved_and_deleted_alone() {
    let place = Place::new();
    let mut app = film(&place);
    let before = place.saved();
    let sound = app.on_lane("A1", 420.0);
    for change in [
        |app: &mut App, sound: At| app.drag(sound, At(sound.0 + 40.0, sound.1), ""),
        |app: &mut App, _: At| app.key("delete"),
        |app: &mut App, _: At| app.key("cmd+x"),
    ] {
        app.click_with(sound, "alt");
        assert_eq!(app.selected().len(), 1);
        edit(&mut app, &place, |app| change(app, sound));
        assert_ne!(items(&place, "audio"), Vec::<Value>::new());
        let (now, was) = (clips(&mut app, "V1"), 3);
        assert_eq!(now.len(), was);
        assert_eq!(now[2]["start"], 240.0);
        app.key("cmd+z");
        app.until("undone", |_| place.saved() == before);
    }
}

#[test]
fn files_land_in_the_opened_sequence() {
    let place = Place::new();
    let mut app = film(&place);
    let picture = place.path().join("chart.png");
    make(
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=640x360:d=1",
            "-frames:v",
            "1",
        ],
        &picture,
    );
    drop_on(&mut app, ("V1", 445.0), &picture, false);
    app.until("the picture", |app| clips(app, "V1").len() == 4);
    let first = app.on_lane("V1", 150.0);
    app.right_click(first);
    choose(&mut app, &["Nest"]);
    app.until("a sequence", |_| place.saved()["sequences"].is_array());
    app.double_click(first);
    app.until("it is open", |app| app.find("Back to Film").is_some());
    app.press("Fit the project");
    let head = app.place("V1, Main");
    app.right_click(head);
    choose(&mut app, &["Add track", "Video track"]);
    app.until("a second track", |app| app.find("V2, Video").is_some());
    let take = place.path().join("take-3.mp4");
    drop_on(&mut app, ("V1", 148.0), &take, false);
    app.until("the take", |app| clips(app, "V1").len() == 2);
    drop_on(&mut app, ("V2", 20.0), &picture, false);
    app.until("the picture", |app| clips(app, "V2").len() == 1);
    app.picture("in-the-sequence");
    let before = place.saved();
    let new = place.clip("new.mp4", 2);
    drop_on(&mut app, ("V1", 235.0), &new, false);
    app.until("the new file", |app| clips(app, "V1").len() == 3);
    assert_eq!(clips(&mut app, "A1").len(), 3);
    app.wait();
    app.picture("new-in-the-sequence");
    app.key("cmd+z");
    app.until("one step", |_| place.saved() == before);
    app.key("cmd+z");
    app.until("one step back", |app| clips(app, "V2").is_empty());
    assert_eq!(clips(&mut app, "V1").len(), 2);
}

//! The tiles of the library: their keys, what they show in the viewer, and what they say about the
//! chosen cut.

use std::time::Duration;

use serde_json::{Value, json};

use crate::app::{App, At};
use crate::effects::show_group;
use crate::real::{Place, clips, import};

fn rest() {
    std::thread::sleep(Duration::from_millis(400));
}

fn change(app: &mut App, item: &str, set: &Value) {
    let ops = json!([{ "op": "update_item", "item": item, "set": set }]);
    app.tell(json!({ "do": "call", "method": "project.edit", "payload": { "ops": ops } }));
    app.wait();
}

fn chips(app: &mut App) -> Vec<Value> {
    app.state()["chat"]["chips"].as_array().unwrap().clone()
}

#[test]
fn a_key_on_a_tile_is_for_its_media_and_never_for_the_timeline() {
    let place = Place::new();
    let mut app = place.with_clip(6);
    import(&mut app, &[&place.clip("other.mp4", 4)]);
    let shot = app.on_lane("V1", 20.0);
    app.click(shot);
    let selected = app.selected();
    assert!(!selected.is_empty());

    app.press("other.mp4, 0:04");
    for key in ["shift+delete", "cmd+d", "s", "cmd+x"] {
        app.key(key);
        assert_eq!(clips(&mut app, "V1").len(), 1, "{key}");
    }
    app.key("cmd+l");
    app.until("the media in the chat", |app| {
        chips(app).iter().any(|chip| chip == "other.mp4")
    });
    assert_eq!(chips(&mut app).len(), 1);

    app.press("other.mp4, 0:04");
    app.key("delete");
    app.until("no media", |app| app.find("other.mp4, 0:04").is_none());
    assert_eq!(app.selected(), selected);
    rest();
    app.key("delete");
    assert_eq!(clips(&mut app, "V1").len(), 1, "the second press");

    app.press("shot.mp4, 0:06");
    app.key("delete");
    app.until("a question", |app| {
        app.says("Remove shot.mp4 from the project?")
    });
    app.picture("tile-removes");
    app.press("Cancel");
    assert_eq!(clips(&mut app, "V1").len(), 1);

    app.press("Titles");
    app.press("Add title at the playhead");
    app.until("the title", |app| !clips(app, "V2").is_empty());
    app.key("delete");
    app.until("the title goes with its key", |app| {
        clips(app, "V2").is_empty()
    });
    assert_eq!(clips(&mut app, "V1").len(), 1);
}

#[test]
fn the_frame_under_the_pointer_shows_large_until_the_pointer_leaves() {
    let place = Place::new();
    let mut app = place.with_clip(6);
    import(&mut app, &[&place.clip("other.mp4", 4)]);
    app.key("home");
    let tile = app.place("other.mp4, 0:04");
    let At(x, y) = At(tile.0, tile.1 - 20.0);
    let viewer = app.place("Viewer");

    app.pointer("move", At(x, y), 0, "");
    app.pointer("move", viewer, 0, "");
    assert_eq!(app.state_now()["glimpse"], Value::Null, "it only crossed");
    rest();
    assert_eq!(app.state_now()["glimpse"], Value::Null);

    app.picture("glimpse-before");
    app.pointer("move", At(x, y), 0, "");
    let start = std::time::Instant::now();
    app.until("the frame", |app| !app.state_now()["glimpse"].is_null());
    println!("shown after {:?}", start.elapsed());
    let first = app.state_now()["glimpse"][1].as_f64().unwrap();
    assert!((40.0..80.0).contains(&first), "{first}");
    app.picture("glimpse");
    app.pointer("move", At(x + 30.0, y), 0, "");
    app.until("a later frame", |app| {
        app.state_now()["glimpse"][1].as_f64() > Some(first + 10.0)
    });
    let state = app.state();
    assert_eq!(state["frame"], 0.0, "the playhead stays");
    assert_eq!(state["source"], Value::Null);
    app.pointer("move", viewer, 0, "");
    app.until("the timeline", |app| app.state_now()["glimpse"].is_null());
    app.picture("glimpse-after");

    app.key("space");
    app.until("it plays", |app| app.state_now()["playing"] == true);
    app.pointer("move", At(x, y), 0, "");
    rest();
    assert_eq!(
        app.state_now()["glimpse"],
        Value::Null,
        "never while playing"
    );
}

#[test]
fn a_replacement_starts_at_the_frame_under_the_pointer() {
    let place = Place::new();
    let mut app = place.with_clip(6);
    import(&mut app, &[&place.clip("other.mp4", 4)]);
    app.key("home");
    app.key("shift+right");
    app.key("i");
    app.key("shift+right");
    app.key("o");
    let tile = app.place("other.mp4, 0:04");
    let over = At(tile.0, tile.1 - 20.0);
    app.pointer("move", over, 0, "");
    app.right_click(over);
    app.picture("tile-menu");
    app.press("Replace In to Out with this, from 0:02");
    app.until("the piece", |app| clips(app, "V1").len() == 3);
    let piece = clips(&mut app, "V1")[1].clone();
    assert_eq!(piece["name"], "other.mp4");
    let from = piece["in"].as_f64().unwrap();
    assert!((50.0..70.0).contains(&from), "{from}");
}

fn is_toast_inside(app: &mut App, picture: &str) {
    app.picture(picture);
    let edges = |node: &Value| {
        let number = |name: &str| node[name].as_f64().unwrap();
        let (left, top) = (number("x"), number("y"));
        (left, top, left + number("width"), top + number("height"))
    };
    let viewer = edges(&app.find("Viewer").unwrap());
    let tree = app.tree();
    let toast = tree.iter().find(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        name.starts_with("Not enough footage")
    });
    let toast = edges(toast.unwrap());
    let is_inside =
        viewer.0 < toast.0 && viewer.1 < toast.1 && toast.2 < viewer.2 && toast.3 < viewer.3;
    assert!(is_inside, "{picture}: {toast:?} in {viewer:?}");
}

#[test]
fn a_cut_without_footage_offers_to_trim() {
    let place = Place::new();
    let mut app = place.with_clip(3);
    import(&mut app, &[&place.clip("other.mp4", 3)]);
    app.press("Add other.mp4 to the end of the main track");
    app.until("both", |app| clips(app, "V1").len() == 2);
    let cut = app.on_lane("V1", 90.0);
    app.click(cut);
    assert!(app.state()["cut"].is_string());
    app.press("Effects");
    show_group(&mut app, "All effects", "Transitions");
    app.picture("transitions-fit");
    app.press("Crossfade");
    app.until("the offer", |app| app.find("Trim to fit").is_some());
    for (width, height) in [(1440, 900), (960, 600)] {
        app.resize(width, height);
        app.wait();
        is_toast_inside(&mut app, &format!("toast-{width}"));
    }
    app.key("cmd+alt+2");
    app.key("cmd+alt+3");
    app.wait();
    is_toast_inside(&mut app, "toast-timeline-view");
    app.key("cmd+alt+2");
    app.resize(1440, 900);
    app.wait();
    app.press("Trim to fit");
    app.until("the transition", |app| {
        clips(app, "V1")[1]["transition"][0] == "transition.crossfade"
    });
    app.picture("transitions-trimmed");
    let lengths = |app: &mut App| -> Vec<f64> {
        let clips = clips(app, "V1");
        clips
            .iter()
            .filter_map(|clip| clip["duration"].as_f64())
            .collect()
    };
    let trimmed = lengths(&mut app);
    assert!(
        trimmed.iter().all(|it| (80.0..90.0).contains(it)),
        "{trimmed:?}"
    );
    app.key("cmd+z");
    app.until("one step back", |app| lengths(app) == [90.0, 90.0]);
    assert!(clips(&mut app, "V1")[1]["transition"].is_null());
}

#[test]
fn signs_say_that_a_clip_is_reversed_muted_or_locked() {
    let place = Place::new();
    let mut app = place.with_clip(6);
    import(&mut app, &[&place.clip("other.mp4", 3)]);
    app.press("Add other.mp4 to the end of the main track");
    app.until("both", |app| clips(app, "V1").len() == 2);
    app.press("Fit the project");
    let ids: Vec<String> = clips(&mut app, "V1")
        .iter()
        .map(|clip| clip["id"].as_str().unwrap().to_string())
        .collect();
    assert!(!app.says("muted"), "its sound plays beside it");
    let sound = clips(&mut app, "A1")[0]["id"].as_str().unwrap().to_string();
    change(&mut app, &ids[0], &json!({ "reverse": true, "speed": 0.5 }));
    change(&mut app, &ids[1], &json!({ "locked": true }));
    change(&mut app, &sound, &json!({ "mute": true }));
    app.until("the signs", |app| app.says("linked, reversed, muted"));
    assert!(app.says("linked, locked"));
    app.picture("signs");
    for _ in 0..6 {
        app.key("-");
    }
    app.picture("signs-far");
}

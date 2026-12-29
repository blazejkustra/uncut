//! A media of the library in the viewer, beside the timeline.

use serde_json::json;

use crate::app::{App, At};
use crate::real::{Place, clips, import};

fn tile(app: &mut App, name: &str) -> At {
    app.place(name)
}

#[test]
fn a_media_plays_on_its_own_and_its_marked_part_goes_on_the_timeline() {
    let place = Place::new();
    let mut app = place.with_clip(6);
    import(&mut app, &[&place.clip("other.mp4", 9)]);
    app.key("home");
    for _ in 0..3 {
        app.key("right");
    }

    let over = tile(&mut app, "other.mp4, 0:09");
    app.pointer("move", over, 0, "");
    app.key("space");
    app.until("the other one plays", |app| {
        let state = app.state_now();
        state["source"]["playing"] == true && state["source"]["frame"].as_f64() > Some(5.0)
    });
    let state = app.state_now();
    assert_eq!(state["playing"], false, "the timeline rests");
    assert_eq!(state["frame"], 3.0);
    app.key("space");
    app.until("a pause", |app| app.state()["source"]["playing"] == false);
    app.picture("source-played");

    app.key("home");
    app.key("shift+right");
    app.key("i");
    app.key("shift+right");
    app.key("shift+right");
    app.key("o");
    let source = app.state()["source"].clone();
    assert_eq!(source["marks"], json!([30.0, 90.0]), "{source}");
    app.picture("source-marked");
    app.press("Add In to Out");
    app.until("on the timeline", |app| clips(app, "V1").len() > 1);
    let added = clips(&mut app, "V1");
    let added = added.iter().find(|clip| clip["name"] == "other.mp4");
    let added = added.expect("the marked part");
    assert_eq!(
        (&added["in"], &added["duration"]),
        (&json!(30.0), &json!(60.0))
    );

    app.key("escape");
    let state = app.state();
    assert_eq!(state["source"], json!(null));
    assert_eq!(state["frame"], 3.0, "the timeline is where it was");

    let over = tile(&mut app, "shot.mp4, 0:06");
    app.double_click(over);
    app.until("open", |app| app.state()["source"]["playing"] == false);
    app.key("space");
    app.until("it plays", |app| {
        app.state_now()["source"]["playing"] == true
    });
    let lane = app.on_lane("V1", 20.0);
    app.click(lane);
    app.until("the timeline again", |app| app.state()["source"].is_null());

    let over = tile(&mut app, "other.mp4, 0:09");
    app.double_click(over);
    app.until("open again", |app| !app.state()["source"].is_null());
    assert_eq!(marks(&mut app), json!([30.0, 90.0]), "its In and Out");
    app.key("escape");
    let over = tile(&mut app, "other.mp4, 0:09");
    app.right_click(over);
    app.press("Play in viewer");
    app.until("it plays from its menu", |app| {
        app.state_now()["source"]["playing"] == true
    });
}

fn marks(app: &mut App) -> serde_json::Value {
    app.state()["source"]["marks"].clone()
}

fn on_strip(app: &mut App, part: f64) -> At {
    let strip = app.find("The whole media").unwrap();
    let side = |name: &str| strip[name].as_f64().unwrap();
    let across = side("x") + side("width") * part;
    At(across, side("y") + side("height") / 2.0)
}

/// A minute of footage has five points a second, so the handles lie on what is near a mark.
#[test]
fn a_click_beside_a_mark_moves_the_playhead_and_no_mark_goes_silently() {
    let place = Place::new();
    let mut app = place.with_clip(60);
    let over = tile(&mut app, "shot.mp4, 1:00");
    app.double_click(over);
    app.until("open", |app| !app.state()["source"].is_null());
    let width = |app: &mut App| app.find("The whole media").unwrap()["width"].clone();
    let before = width(&mut app);
    app.press("Time");
    app.key("cmd+a");
    app.write("0:12");
    app.key("return");
    app.until("at 12 s", |app| app.state()["source"]["frame"] == 360.0);
    app.key("i");
    let beside = on_strip(&mut app, 12.6 / 60.0);
    app.click(beside);
    app.until("the playhead", |app| {
        app.state()["source"]["frame"].as_f64() > Some(365.0)
    });
    assert_eq!(marks(&mut app)[0], 360.0);
    app.picture("source-beside-in");
    app.key("o");
    let out = marks(&mut app)[1].as_f64().unwrap();
    assert!((365.0..400.0).contains(&out), "{out}");
    assert_eq!(width(&mut app), before, "the strip keeps its width");

    app.key("home");
    app.key("o");
    app.until("said", |app| {
        app.state()["toast"] == "Out has to come after In"
    });
    assert_eq!(marks(&mut app), json!([360.0, out]));

    let handle = on_strip(&mut app, 12.2 / 60.0);
    let to = on_strip(&mut app, 0.5);
    app.drag(handle, to, "");
    app.until("dragged", |app| marks(app)[0] == out - 1.0);
    assert_eq!(marks(&mut app)[1], out, "a handle stops before the other");
    app.key("end");
    app.key("left");
    app.key("i");
    app.until("said", |app| {
        app.state()["toast"] == "Out was before the new In, so it's cleared"
    });
    app.picture("source-out-cleared");
}

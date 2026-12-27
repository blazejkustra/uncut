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
    app.right_click(over);
    app.press("Play in viewer");
    app.until("it plays from its menu", |app| {
        app.state_now()["source"]["playing"] == true
    });
}

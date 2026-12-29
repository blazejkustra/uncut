//! Locked stretches of the timeline.

use serde_json::{Value, json};

use crate::app::App;
use crate::context::at_ruler;
use crate::real::{Place, clips};

fn choose_on_ruler(app: &mut App, frame: f64, entry: &str) {
    let ruler = at_ruler(app, frame);
    app.right_click(ruler);
    app.press(entry);
    app.wait();
}

fn stretches(place: &Place) -> Value {
    let project = place.saved();
    let sections = project["sections"].as_array().cloned().unwrap_or_default();
    let mut spans: Vec<_> = sections
        .iter()
        .map(|it| json!([it["state"], it["start"], it["end"]]))
        .collect();
    spans.sort_by_key(|span| span[1].as_i64());
    json!(spans)
}

fn mark(app: &mut App, from: f64, to: f64) {
    let ends = [from, to].map(|frame| at_ruler(app, frame));
    app.drag(ends[0], ends[1], "cmd+shift");
}

#[test]
fn everything_but_a_stretch_locks_plays_and_unlocks() {
    let place = Place::new();
    let mut app = place.with_clip(6);
    mark(&mut app, 60.0, 120.0);
    choose_on_ruler(&mut app, 90.0, "Lock all but In to Out");
    let around = json!([["locked", 0, 60], ["locked", 120, 180]]);
    app.until("saved", |_| stretches(&place) == around);
    app.picture("sections-locked");

    let on_it = app.on_lane("V1", 30.0);
    app.click(on_it);
    app.key("delete");
    app.until("why nothing happens", |app| {
        app.state()["toast"].to_string().contains("locked section")
    });
    assert_eq!(clips(&mut app, "V1").len(), 1);
    app.picture("sections-refused");

    choose_on_ruler(&mut app, 150.0, "Play from here");
    app.until("it plays from its start", |app| {
        app.state_now()["frame"].as_f64() > Some(120.0)
    });
    app.key("space");

    choose_on_ruler(&mut app, 150.0, "Unlock");
    app.until("one is open", |_| {
        stretches(&place) == json!([["locked", 0, 60]])
    });

    mark(&mut app, 120.0, 150.0);
    choose_on_ruler(&mut app, 135.0, "Lock In to Out");
    let both = json!([["locked", 0, 60], ["locked", 120, 150]]);
    app.until("saved", |_| stretches(&place) == both);
}

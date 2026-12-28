//! A zoom to a part of a clip, drawn on its picture and changed on the clip in the timeline, in the
//! app with its own service.

use serde_json::Value;

use crate::app::{App, At};
use crate::real::Place;

fn on_picture(app: &mut App, across: f64, down: f64) -> At {
    let picture = app.state()["onPicture"]["picture"].clone();
    let side = |index: usize| picture[index].as_f64().unwrap();
    At(side(0) + across * side(2), side(1) + down * side(3))
}

/// Frame and scale of each key.
fn keys(app: &mut App) -> Vec<(f64, f64)> {
    let item = app.state()["item"].clone();
    let keys = item["keys"].as_array().cloned().unwrap_or_default();
    let read = |key: &Value| {
        (
            key["frame"].as_f64().unwrap(),
            key["scale"].as_f64().unwrap(),
        )
    };
    keys.iter().map(read).collect()
}

fn on_zoom(app: &mut App, frame: f64) -> At {
    let At(x, y) = app.on_lane("V1", frame);
    At(x, y + 11.0)
}

#[test]
fn a_part_that_is_drawn_becomes_a_zoom_that_is_changed_on_the_clip() {
    let place = Place::new();
    let mut app = place.with_clip(8);
    app.key("home");
    app.key("shift+right");
    app.key("z");
    app.until("drawing", |app| app.state()["onPicture"]["zooms"] == true);
    let from = on_picture(&mut app, 0.5, 0.5);
    let to = on_picture(&mut app, 0.9, 0.7);
    app.pull(from, to, "");
    app.picture("zoom-drawn");
    app.pointer("up", to, 1, "");
    let fps = 30.0;
    let made = keys(&mut app);
    let frames: Vec<f64> = made.iter().map(|key| key.0).collect();
    assert_eq!(frames, [fps, fps + 21.0, fps + 96.0, fps + 117.0]);
    assert!((made[1].1 - 2.5).abs() < 0.05, "{made:?}");
    assert_eq!(app.number("frame"), fps + 21.0);
    assert_eq!(app.state()["onPicture"]["zooms"], false);
    app.wait();
    app.picture("zoom-made");

    let end = on_zoom(&mut app, fps + 116.0);
    let later = on_zoom(&mut app, fps + 146.0);
    app.drag(end, later, "cmd");
    let longer = keys(&mut app);
    assert!((longer[3].0 - fps - 147.0).abs() < 3.0, "{longer:?}");
    let body = on_zoom(&mut app, fps + 40.0);
    let earlier = on_zoom(&mut app, fps + 25.0);
    app.drag(body, earlier, "cmd");
    let moved = keys(&mut app);
    assert!((moved[0].0 - fps + 15.0).abs() < 3.0, "{moved:?}");
    assert_eq!(moved[3].0 - moved[0].0, longer[3].0 - longer[0].0);

    let At(x, y) = on_zoom(&mut app, 100.0);
    app.click(At(x, y - 14.0));
    app.key("home");
    for _ in 0..3 {
        app.key("shift+right");
    }
    app.press("Zoom to a part of the picture");
    let corner = on_picture(&mut app, 0.02, 0.02);
    let to = on_picture(&mut app, 0.3, 0.3);
    app.drag(corner, to, "");
    let two = keys(&mut app);
    assert_eq!(two.len(), 6, "it goes on to the next part: {two:?}");
    app.wait();
    app.picture("zoom-two");

    app.key("delete");
    assert_eq!(keys(&mut app).len(), 4);
    assert!(app.state()["item"].is_object(), "the clip is still there");
    let last = on_zoom(&mut app, 40.0);
    app.right_click(last);
    app.press("Remove the zoom");
    assert_eq!(keys(&mut app), []);
}

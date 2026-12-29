//! Markers and scenes over the ruler.

use crate::app::{App, At};

/// A frame on the ruler.
pub fn on_ruler(app: &mut App, frame: f64) -> At {
    let lane = app.on_lane("V1", frame);
    let top = app.number_in("/lanesAt/1");
    At(lane.0, top - 10.0)
}

#[test]
fn markers_and_scenes_are_named_moved_and_removed() {
    let mut app = App::film();
    let at = on_ruler(&mut app, 150.0);
    app.right_click(at);
    app.press("Add a named marker…");
    app.write("Sunset");
    app.key("return");
    app.wait();
    let marker = app.place("Sunset at 0:05");

    let later = app.on_lane("V1", 240.0);
    app.drag(marker, At(marker.0 + later.0 - at.0, marker.1), "");
    app.wait();
    let marker = app.place("Sunset at 0:08");
    app.click(marker);
    assert_eq!(app.number("frame"), 240.0);

    let from = on_ruler(&mut app, 60.0);
    let to = on_ruler(&mut app, 200.0);
    app.drag(from, to, "shift");
    let inside = on_ruler(&mut app, 120.0);
    app.right_click(inside);
    app.press("Make In to Out a scene…");
    app.write("Harbour");
    app.key("return");
    app.wait();
    app.picture("markers");
    assert!(app.tree().iter().any(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        name.starts_with("Scene Harbour")
    }));

    let marker = app.place("Sunset at 0:08");
    app.right_click(marker);
    app.press("Remove");
    app.wait();
    assert!(app.find("Sunset at 0:08").is_none());
}

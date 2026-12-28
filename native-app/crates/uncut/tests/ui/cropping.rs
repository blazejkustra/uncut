//! A clip cropped where it is seen, in the app with its own service.

use serde_json::Value;

use crate::app::{App, At};
use crate::inspector::{at, slider};
use crate::real::Place;

fn point(value: &Value) -> At {
    At(value[0].as_f64().unwrap(), value[1].as_f64().unwrap())
}

fn handle(app: &mut App, name: &str) -> At {
    point(&app.state()["onPicture"]["handles"][name])
}

fn crop(app: &mut App) -> [f64; 4] {
    let state = app.state();
    let effects = state["item"]["effects"].as_array().unwrap();
    let mask = effects.iter().find(|it| it["module"] == "effect.mask");
    let params = &mask.expect("a crop")["params"];
    ["x", "y", "w", "h"].map(|key| params[key].as_f64().unwrap())
}

#[test]
fn a_clip_is_cropped_in_the_picture_and_slides_under_its_crop() {
    let place = Place::new();
    let mut app = place.with_clip(4);
    app.press("Inspector");
    let on_lane = app.on_lane("V1", 30.0);
    app.click(on_lane);
    let middle = point(&app.state()["onPicture"]["boxes"][0]["at"]);
    app.double_click(middle);
    app.until("cropping", |app| app.state()["onPicture"]["crops"] == true);
    let left = handle(&mut app, "Size(Grip(-1, 0))");
    app.drag(left, At(left.0 + 90.0, left.1), "");
    let corner = handle(&mut app, "Size(Grip(1, 1))");
    let to = At(corner.0 - 60.0, corner.1 - 80.0);
    app.pull(corner, to, "");
    app.picture("crop-pulled");
    app.pointer("up", to, 1, "");
    let [x, y, w, h] = crop(&mut app);
    assert!(x > 100.0 && y == 0.0 && w < 1920.0 - x && h < 1080.0);

    app.drag(middle, At(middle.0 + 20.0, middle.1), "");
    let slid = crop(&mut app);
    assert!(slid[0] < x && slid[1..] == [y, w, h], "{slid:?}");
    let place = app.number_in("/item/transform/x");
    assert_eq!(place, x - slid[0]);

    app.key("escape");
    assert_eq!(app.state()["onPicture"]["crops"], false);
    assert!(app.state()["item"].is_object(), "still selected");
    app.wait();
    app.picture("crop-done");
    app.press("Crop in the picture");
    assert_eq!(app.state()["onPicture"]["crops"], true);
    let right = handle(&mut app, "Size(Grip(1, 0))");
    app.drag(right, At(right.0 - 60.0, right.1), "shift");
    let shaped = crop(&mut app);
    assert!((shaped[2] / shaped[3] - w / h).abs() < 0.02, "{shaped:?}");

    let before = app.state()["item"]["transform"].clone();
    let corner = handle(&mut app, "Size(Grip(1, 1))");
    let beside = At(corner.0 + 5.0, corner.1 - 25.0);
    app.drag(beside, At(beside.0 - 30.0, beside.1), "");
    assert_eq!(app.state()["onPicture"]["crops"], true);
    assert_eq!(app.state()["item"]["transform"], before);
    assert!(crop(&mut app)[2] < shaped[2], "its edge went along");
    app.press("Done");
    assert_eq!(app.state()["onPicture"]["crops"], false);

    app.press("Crop in the picture");
    let round = slider(&mut app, "Crop, corner radius");
    let to = at(&round, 0.6);
    app.pull(at(&round, 0.0), to, "");
    assert_eq!(app.state()["onPicture"]["crops"], false);
    app.picture("crop-by-value");
    app.pointer("up", to, 1, "");
}

//! What the Inspector sets is seen in the picture, in the app with its own service.

use std::fs;

use serde_json::json;

use crate::app::App;
use crate::formats::add_title;
use crate::inspector::{flip, pick, press, typed};
use crate::real::Place;

fn open_at(app: &mut App, lane: &str) {
    app.press("Inspector");
    app.resize(1440, 900);
    let place = app.on_lane(lane, 30.0);
    app.click(place);
}

/// The colour at a part of the picture.
fn colour_at(app: &mut App, across: f64, down: f64) -> [u8; 3] {
    app.wait();
    let state = app.state();
    let read = |path: String| state.pointer(&path).unwrap().as_f64().unwrap();
    let picture = [0, 1, 2, 3].map(|index| read(format!("/onPicture/picture/{index}")));
    let shot = app.pixels();
    let density = f64::from(shot.width()) / read("/window/0".to_string());
    let x = (picture[0] + picture[2] * across) * density;
    let y = (picture[1] + picture[3] * down) * density;
    let [red, green, blue, _] = shot.get_pixel(x as u32, y as u32).0;
    [red, green, blue]
}

#[test]
fn a_clip_is_cropped_and_silenced_and_says_it_has_no_beat() {
    let place = Place::new();
    let mut app = place.with_clip(4);
    open_at(&mut app, "V1");
    app.until("the footage", |app| colour_at(app, 0.9, 0.3)[2] > 200);
    let before = colour_at(&mut app, 0.9, 0.3);
    flip(&mut app, "Crop");
    typed(&mut app, "Crop, w", "900");
    app.until("the crop", |app| colour_at(app, 0.9, 0.3) != before);
    app.picture("clip-cropped");
    flip(&mut app, "Mute");
    let is_silent = |place: &Place| place.saved().to_string().contains("\"mute\":true");
    app.until("silence", |_| is_silent(&place));
    press(&mut app, "Find beats");
    app.until("an answer", |app| !app.says_now("beats"));
    app.picture("clip-sound");
    app.resize(960, 640);
    app.press("Inspector");
    app.picture("clip-small");
}

#[test]
fn a_background_becomes_a_gradient_of_three_colours_with_grain() {
    let place = Place::new();
    let mut project = place.saved();
    let main = project["tracks"].as_array_mut().unwrap();
    let main = main.iter_mut().find(|it| it["kind"] == "video").unwrap();
    main["items"] = json!([{
        "id": "ground", "type": "component", "component": "component.solid",
        "duration": 90, "props": { "color": "#0B1D3A" },
    }]);
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();
    let mut app = place.open();
    open_at(&mut app, "V1");
    app.until("one colour", |app| {
        colour_at(app, 0.5, 0.95) == [0x0b, 0x1d, 0x3a]
    });
    pick(&mut app, "Fill, One colour", "Linear gradient");
    flip(&mut app, "Middle colour");
    typed(&mut app, "Angle", "180");
    let props = |app: &mut App| app.state()["item"]["props"].clone();
    assert_eq!(props(&mut app)["angle"], 180.0);
    assert_eq!(props(&mut app)["via"], "#2A1A4A");
    app.until("the end colour", |app| colour_at(app, 0.5, 0.98)[0] > 0x33);
    typed(&mut app, "Grain", "40");
    assert_eq!(props(&mut app)["noise"], 0.4);
    app.picture("background");
    pick(&mut app, "Fill, Linear gradient", "One colour");
    assert_eq!(props(&mut app), json!({ "color": "#0B1D3A", "noise": 0.4 }));
}

#[test]
fn a_text_grows_into_the_picture_with_the_move_it_was_given() {
    let place = Place::new();
    add_title(&place);
    let mut app = place.with_clip(4);
    open_at(&mut app, "V2");
    press(&mut app, "Animation");
    pick(&mut app, "In, None", "Zoom");
    typed(&mut app, "From size", "20");
    typed(&mut app, "In length", "1");
    app.focus("AXButton", "Play");
    let frame = |app: &mut App| app.state()["frame"].as_f64().unwrap();
    for _ in 0..12 {
        app.key("right");
    }
    assert_eq!(frame(&mut app), 12.0);
    app.picture("text-growing");
    let first_letter = |app: &mut App| colour_at(app, 0.114, 0.807);
    app.until("footage beside it", |app| first_letter(app)[2] < 60);
    for _ in 0..30 {
        app.key("right");
    }
    app.picture("text-grown");
    app.until("the letter", |app| first_letter(app)[2] > 200);
}

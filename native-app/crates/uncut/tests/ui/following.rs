//! An item that follows an object in the footage, on the real service with Apple's Vision.

use std::fs;

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::real::{Place, clips, import, make};

/// The left edge of the patch at a second of the footage, in its 1280 by 720 pixels.
const START: f64 = 120.0;
const PER_SECOND: f64 = 160.0;

fn moving_patch(place: &Place) -> std::path::PathBuf {
    let path = place.path().join("patch.mp4");
    let ground = "gradients=s=1280x720:r=30:d=4:c0=0x31465c:c1=0x5c7a63:speed=0.00001";
    let patch = "testsrc2=s=180x180:r=30:d=4";
    let place = format!("[0:v][1:v]overlay=x='{START}+t*{PER_SECOND}':y=270");
    let arguments = ["-f", "lavfi", "-i", ground, "-f", "lavfi", "-i", patch];
    let rest = ["-filter_complex", &place, "-pix_fmt", "yuv420p"];
    make(&[&arguments[..], &rest[..]].concat(), &path);
    path
}

fn title(place: &Place) -> Value {
    let saved = place.saved();
    let tracks = saved["tracks"].as_array().cloned().unwrap_or_default();
    let mut items = tracks.iter().flat_map(|track| track["items"].as_array());
    let find = |items: &Vec<Value>| items.iter().find(|item| item["type"] == "text").cloned();
    items.find_map(find).unwrap_or_default()
}

pub fn into_sight(app: &mut App, name: &str) -> At {
    let bottom = app.number_in("/window/1") - app.number_in("/panels/timeline") - 16.0;
    for _ in 0..60 {
        let at = middle(&app.find_role("AXButton", name));
        let down = match at.1 {
            y if y < 96.0 => 50,
            y if y > bottom => -50,
            _ => return at,
        };
        app.scroll(At(at.0, 300.0), down);
    }
    panic!("{name} never came into sight");
}

/// A point of the footage in the window.
fn on_footage(app: &mut App, x: f64, y: f64) -> At {
    let [left, top, width] =
        [0, 1, 2].map(|side| app.number_in(&format!("/onPicture/picture/{side}")));
    let scale = width / 1280.0;
    At(left + x * scale, top + y * scale)
}

#[test]
fn a_title_follows_the_object_in_the_box_as_one_edit() {
    let place = Place::new();
    let patch = moving_patch(&place);
    let mut app = place.open();
    import(&mut app, &[&patch]);
    app.press("Add patch.mp4 to the end of the main track");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    app.key("home");
    app.press("Titles");
    app.press("Add title at the playhead");
    app.until("a title", |_| title(&place).is_object());
    app.press("Inspector");
    let follow = into_sight(&mut app, "Follow an object");
    app.click(follow);
    app.until("asked for a box", |app| {
        app.says("Draw a box around the object")
    });
    let from = on_footage(&mut app, START - 6.0, 264.0);
    let to = on_footage(&mut app, START + 186.0, 456.0);
    app.pull(from, to, "");
    app.picture("follow-box");
    app.pointer("up", to, 1, "");
    app.until("keys", |_| title(&place)["keys"].is_array());

    let title = title(&place);
    let keys = title["keys"].as_array().unwrap();
    let (first, last) = (&keys[0], &keys[keys.len() - 1]);
    let read = |key: &Value, name: &str| key[name].as_f64().unwrap();
    let seconds = (read(last, "frame") - read(first, "frame")) / 30.0;
    let went = read(last, "x") - read(first, "x");
    let canvas = place.saved()["canvas"]["width"].as_f64().unwrap() / 1280.0;
    let expected = PER_SECOND * seconds * canvas;
    assert!(seconds > 2.0, "{keys:?}");
    assert!(
        (went - expected).abs() < expected * 0.06,
        "{went} instead of {expected}"
    );
    assert!((read(last, "y") - read(first, "y")).abs() < 12.0);
    app.picture("followed");

    app.key("cmd+z");
    app.until("undone", |_| title_has_no_keys(&place));
}

fn title_has_no_keys(place: &Place) -> bool {
    title(place)["keys"].is_null()
}

#[test]
fn a_clip_says_on_its_picture_how_far_its_cutout_is() {
    let place = Place::new();
    let mut app = place.with_clip(8);
    let mut saved = place.saved();
    let tracks = saved["tracks"].as_array_mut().unwrap();
    let main = tracks.iter_mut().find(|track| track["role"] == "main");
    main.unwrap()["items"][0]["effects"] = json!([{ "module": "effect.cutout" }]);
    fs::write(place.film().join("project.json"), saved.to_string()).unwrap();
    app.until("how far it is", |app| {
        app.says_now("Removing the background…")
    });
    app.picture_now("cutout-progress");
    let told = |app: &mut App| {
        let tree = app.tree_now();
        let mut names = tree.iter().filter_map(|node| node["name"].as_str());
        let line = names.find(|name| name.starts_with("Removing the background"));
        line.map(str::to_owned)
    };
    while let Some(before) = told(&mut app) {
        app.until("more of it", |app| told(app).as_ref() != Some(&before));
    }
}

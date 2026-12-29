//! Items taken hold of where they are seen: moved, sized, turned and typed in the picture.

use serde_json::Value;

use crate::app::{App, At};
use crate::inspector::{press, typed};

fn film_at(frame: f64, lane: &str) -> App {
    let mut app = App::start(&["--sample", "film", "--size", "1440x900"]);
    let ruler = app.on_lane(lane, frame);
    app.click(ruler);
    app
}

fn point(value: &Value) -> At {
    At(value[0].as_f64().unwrap(), value[1].as_f64().unwrap())
}

fn handle(app: &mut App, name: &str) -> At {
    let state = app.state();
    let handles = &state["onPicture"]["handles"];
    assert!(handles[name].is_array(), "no handle {name} in {handles}");
    point(&handles[name])
}

fn box_at(app: &mut App) -> At {
    point(&app.state()["onPicture"]["boxes"][0]["at"])
}

/// Left, top, width and height of the first box, on the canvas.
fn area(app: &mut App) -> [f64; 4] {
    let state = app.state();
    let area = &state["onPicture"]["boxes"][0]["area"];
    [0, 1, 2, 3].map(|index| area[index].as_f64().unwrap())
}

fn revision(app: &mut App) -> f64 {
    app.number_in("/project/revision")
}

fn by(at: At, across: f64, down: f64) -> At {
    At(at.0 + across, at.1 + down)
}

fn near(a: f64, b: f64, by: f64) -> bool {
    (a - b).abs() <= by
}

#[test]
fn a_clip_is_sized_moved_and_turned_in_the_picture() {
    let mut app = film_at(50.0, "V1");
    let whole = area(&mut app);
    let before = revision(&mut app);
    let corner = handle(&mut app, "Size(Grip(1, 1))");
    let to = by(corner, -200.0, -112.0);
    app.pull(corner, to, "");
    assert_eq!(app.state()["item"]["transform"], Value::Null);
    app.picture("on-picture-size");
    app.pointer("up", to, 1, "");
    let small = area(&mut app);
    assert!(small[2] < whole[2] * 0.8, "{small:?}");
    assert!(near(small[2] / small[3], whole[2] / whole[3], 0.02));
    assert_eq!(revision(&mut app), before + 1.0);

    let middle = box_at(&mut app);
    app.drag(middle, by(middle, 60.0, 30.0), "");
    let moved = area(&mut app);
    assert!(moved[0] > small[0] && moved[1] > small[1], "{moved:?}");
    assert!(near(moved[2], small[2], 1.0));

    let turn = handle(&mut app, "Turn");
    let middle = box_at(&mut app);
    let arm = middle.1 - turn.1;
    app.drag(turn, At(middle.0 + arm.abs(), middle.1), "shift");
    let state = app.state();
    assert_eq!(
        state["item"]["transform"]["rotate"].as_f64().unwrap().abs(),
        90.0
    );
    app.picture("on-picture-turned");
    app.key("cmd+z");
    app.key("cmd+z");
    app.key("cmd+z");
    assert_eq!(area(&mut app), whole);
}

#[test]
fn a_box_sticks_to_the_middle_of_the_canvas_and_says_so() {
    let mut app = film_at(50.0, "V1");
    let corner = handle(&mut app, "Size(Grip(1, 1))");
    app.drag(corner, by(corner, -240.0, -135.0), "");
    let state = app.state();
    let scale = state["onPicture"]["scale"].as_f64().unwrap();
    let [x, y, w, h] = area(&mut app);
    let from = box_at(&mut app);
    let away = (
        (960.0 - x - w / 2.0) * scale + 3.0,
        (540.0 - y - h / 2.0) * scale + 3.0,
    );
    let to = by(from, away.0, away.1);
    app.pull(from, to, "");
    assert_eq!(app.number_in("/onPicture/guides"), 2.0);
    app.picture("on-picture-guides");
    app.pointer("up", to, 1, "");
    let [x, y, w, h] = area(&mut app);
    assert!(near(x + w / 2.0, 960.0, 1.0), "{x} {w}");
    assert!(near(y + h / 2.0, 540.0, 1.0), "{y} {h}");

    let from = box_at(&mut app);
    let to = by(from, 4.0 - x * scale, 60.0);
    app.pull(from, to, "");
    assert_eq!(app.number_in("/onPicture/guides"), 1.0);
    app.pointer("up", to, 1, "");
    assert!(near(area(&mut app)[0], 0.0, 1.0), "at the left edge");
}

#[test]
fn arrow_keys_nudge_the_box_as_one_edit() {
    let mut app = film_at(50.0, "V1");
    let corner = handle(&mut app, "Size(Grip(1, 1))");
    app.drag(corner, by(corner, -240.0, -135.0), "");
    let middle = box_at(&mut app);
    app.click(middle);
    let (before, [x, y, ..]) = (revision(&mut app), area(&mut app));
    for stroke in ["right", "right", "shift+down"] {
        app.key(stroke);
    }
    app.until("kept", |app| revision(app) > before);
    let [now_x, now_y, ..] = area(&mut app);
    assert_eq!((now_x - x, now_y - y), (2.0, 10.0));
    assert_eq!(revision(&mut app), before + 1.0);
}

#[test]
fn a_text_is_typed_and_sized_where_it_is_seen() {
    let mut app = film_at(40.0, "V2");
    let before = app.state()["item"].clone();
    let middle = box_at(&mut app);
    app.double_click(middle);
    assert_eq!(app.state()["onPicture"]["typing"], true);
    app.write("Hello");
    app.key("shift+return");
    app.write("there");
    app.picture("on-picture-typing");
    let caret = |app: &mut App| {
        let at = app.state()["onPicture"]["typed"]["caret"].clone();
        [0, 1].map(|axis| at[axis].as_f64().expect("a caret"))
    };
    let end = caret(&mut app);
    app.key("up");
    let above = caret(&mut app);
    assert!(above[1] < end[1] - 5.0, "{above:?} is over {end:?}");
    app.key("left");
    let before_o = caret(&mut app);
    assert!(before_o[0] < above[0], "{before_o:?} is left of {above:?}");
    app.click(At(end[0], end[1]));
    app.write("!");
    app.key("return");
    let state = app.state();
    assert_eq!(state["onPicture"]["typing"], false);
    assert_eq!(state["item"]["text"], "Hello\nthere!");

    let corner = handle(&mut app, "Size(Grip(1, 1))");
    app.drag(corner, by(corner, 80.0, 40.0), "");
    let size = app.state()["item"]["style"]["size"].as_f64().unwrap();
    assert!(size > 20.0, "{size}");
    app.key("cmd+z");
    let middle = box_at(&mut app);
    app.double_click(middle);
    app.write("Gone");
    app.key("escape");
    assert_eq!(app.state()["item"]["text"], "Hello\nthere!");
    app.key("cmd+z");
    assert_eq!(app.state()["item"]["text"], before["text"]);
}

/// Left, top, width and height of the picture in the window.
fn picture(app: &mut App) -> [f64; 4] {
    let state = app.state();
    let picture = &state["onPicture"]["picture"];
    [0, 1, 2, 3].map(|index| picture[index].as_f64().unwrap())
}

#[test]
fn the_picture_is_made_larger_moved_and_shown_alone() {
    let mut app = film_at(50.0, "V1");
    let fitted = picture(&mut app);
    app.press("Preview size");
    app.press("200 %");
    let large = picture(&mut app);
    assert!(large[2] > fitted[2] * 1.5, "{fitted:?} {large:?}");
    app.key("h");
    let middle = app.place("Viewer");
    app.drag(middle, by(middle, 90.0, 40.0), "");
    let moved = picture(&mut app);
    assert!(near(moved[0] - large[0], 90.0, 1.0), "{large:?} {moved:?}");
    assert!(near(moved[1] - large[1], 40.0, 1.0), "{large:?} {moved:?}");
    app.picture("view-large");
    app.key("v");
    app.pointer("move", middle, 0, "");
    app.pointer("middleDown", middle, 1, "");
    app.pointer("middleDrag", by(middle, -30.0, 0.0), 1, "");
    app.pointer("middleDrag", by(middle, -50.0, -20.0), 1, "");
    app.pointer("middleUp", by(middle, -50.0, -20.0), 1, "");
    let panned = picture(&mut app);
    assert!(
        near(panned[0] - moved[0], -50.0, 1.0),
        "{moved:?} {panned:?}"
    );
    assert!(
        near(panned[1] - moved[1], -20.0, 1.0),
        "{moved:?} {panned:?}"
    );
    app.press("Preview size");
    app.press("Fit");
    assert_eq!(picture(&mut app), fitted);
    let corner = by(middle, -100.0, -60.0);
    let under = |[x, y, w, h]: [f64; 4]| ((corner.0 - x) / w, (corner.1 - y) / h);
    app.scroll_with(corner, 120, "cmd");
    let zoomed = picture(&mut app);
    assert!(zoomed[2] > fitted[2] * 1.5, "{fitted:?} {zoomed:?}");
    let (before, after) = (under(fitted), under(zoomed));
    assert!(near(before.0, after.0, 0.01) && near(before.1, after.1, 0.01));
    app.picture("view-scrolled");
    app.press("Preview size");
    app.press("Fit");
    assert_eq!(picture(&mut app), fitted);
    let density = f64::from(app.pixels().width()) / app.number_in("/window/0");
    for (size, zoom) in [("50 %", 0.5), ("100 %", 1.0)] {
        app.press("Preview size");
        app.press(size);
        assert!(near(picture(&mut app)[2], 1920.0 * zoom / density, 1.0));
    }
    for (down, zoom) in [(400, 8.0), (-400, 0.05)] {
        for _ in 0..12 {
            app.scroll_with(middle, down, "cmd");
        }
        let width = picture(&mut app)[2];
        assert!(near(width, 1920.0 * zoom / density, 1.0), "{zoom} {width}");
    }
    app.press("Preview size");
    app.press("Fit");
    app.press("Full screen");
    app.picture("view-full");
    assert!(picture(&mut app)[2] > fitted[2]);
    app.key("escape");
    assert_eq!(picture(&mut app), fitted);
}

#[test]
fn a_zoomed_clip_moves_until_its_edge_meets_the_frame() {
    let mut app = film_at(50.0, "V1");
    app.press("Inspector");
    let whole = area(&mut app);
    typed(&mut app, "Scale", "200");
    let [x, y, w, h] = area(&mut app);
    assert_eq!([x, y, w, h], [-960.0, -540.0, 3840.0, 2160.0]);
    let from = box_at(&mut app);
    let scale = app.state()["onPicture"]["scale"].as_f64().unwrap();
    let to = by(from, 960.0 * scale - 3.0, 200.0 * scale);
    app.drag(from, to, "");
    let moved = area(&mut app);
    assert!(near(moved[0], 0.0, 1.0), "at the edge: {moved:?}");
    assert!(moved[1] > y && moved[2..] == [w, h], "{moved:?}");
    app.picture("zoomed-to-its-edge");

    let transform = app.state()["item"]["transform"].clone();
    assert_eq!(
        (&transform["x"], &transform["w"]),
        (&960.into(), &1920.into())
    );
    app.press("Zoom inside box");
    assert_eq!(area(&mut app)[2], whole[2], "the box stays");
    app.picture("zoomed-inside-its-box");
}

#[test]
fn a_text_goes_to_the_centre_with_the_words_that_were_just_typed() {
    let mut app = film_at(40.0, "V2");
    app.press("Inspector");
    app.focus("AXTextArea", "Text");
    app.key("cmd+a");
    app.write("Longer words than the title had before");
    press(&mut app, "To the centre");
    let [x, _, w, _] = area(&mut app);
    assert!(near(x + w / 2.0, 960.0, 1.0), "{x} {w}");
}

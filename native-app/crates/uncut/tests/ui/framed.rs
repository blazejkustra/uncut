//! The picture lies whole and in its own shape in the viewer, whatever the window does.

use std::path::Path;

use image::Rgba;
use serde_json::{Value, json};

use crate::app::{App, At};
use crate::real::{Place, import, make};

const INSET: f64 = 14.0;
/// The outline of the chosen clip covers the edge of its picture.
const OUTLINE: f64 = 2.5;
/// Of a window that is dragged to another size.
const STEPS: usize = 6;
const TALL: (f64, f64) = (360.0, 640.0);
const WIDE: (f64, f64) = (640.0, 360.0);

/// Four corners of a rectangle in points of the window.
type Sides = [f64; 4];

/// A colour that nothing of the interface has.
fn magenta(path: &Path, (width, height): (f64, f64)) {
    film_of(path, &format!("color=magenta:s={width}x{height}:r=30:d=2"));
}

fn film_of(path: &Path, picture: &str) {
    let codec = [
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
    ];
    let input = ["-f", "lavfi", "-i", picture];
    make(&[&input[..], &codec[..]].concat(), path);
}

fn sides_of(app: &mut App, name: &str) -> Sides {
    let node = app.find(name).unwrap_or_else(|| panic!("no {name}"));
    let read = |field: &str| node[field].as_f64().unwrap();
    let (x, y) = (read("x"), read("y"));
    [x, y, x + read("width"), y + read("height")]
}

fn is_footage(pixel: &Rgba<u8>) -> bool {
    let [red, green, blue, _] = pixel.0;
    red > 200 && blue > 200 && green < 90
}

/// Where the footage shows in a part of the window.
fn footage_in(app: &mut App, part: &str) -> Option<Sides> {
    let width = app.number_in("/window/0");
    let shot = app.pixels();
    let scale = f64::from(shot.width()) / width;
    let panel = sides_of(app, part).map(|side| side * scale);
    let mut found = None;
    for (x, y, pixel) in shot.enumerate_pixels() {
        let (x, y) = (f64::from(x), f64::from(y));
        let is_inside = (panel[0]..panel[2]).contains(&x) && (panel[1]..panel[3]).contains(&y);
        if !is_inside || !is_footage(pixel) {
            continue;
        }
        let [left, top, right, bottom] = found.unwrap_or([x, y, x + 1.0, y + 1.0]);
        found = Some([
            left.min(x),
            top.min(y),
            right.max(x + 1.0),
            bottom.max(y + 1.0),
        ]);
    }
    found.map(|sides| sides.map(|side| side / scale))
}

fn fits(app: &mut App, shape: (f64, f64), inset: f64) -> Result<(), String> {
    let [left, top, right, bottom] = sides_of(app, "Preview");
    let factor =
        ((right - left - 2.0 * inset) / shape.0).min((bottom - top - 2.0 * inset) / shape.1);
    let (half_width, half_height) = (shape.0 * factor / 2.0, shape.1 * factor / 2.0);
    let centre = ((left + right) / 2.0, (top + bottom) / 2.0);
    let asked = [
        centre.0 - half_width,
        centre.1 - half_height,
        centre.0 + half_width,
        centre.1 + half_height,
    ];
    shows_at(app, asked)
        .map_err(|why| format!("{why}, in a viewer at {:?}", [left, top, right, bottom]))
}

fn shows_at(app: &mut App, asked: Sides) -> Result<(), String> {
    let seen = footage_in(app, "Viewer");
    let is_near = seen.is_some_and(|seen| {
        let mut pairs = seen.iter().zip(&asked);
        pairs.all(|(seen, asked)| (seen - asked).abs() <= OUTLINE)
    });
    let why = || format!("the footage is at {seen:?}, not {asked:?}");
    is_near.then_some(()).ok_or_else(why)
}

fn project(shape: (f64, f64)) -> (Place, App) {
    let place = Place::new();
    let file = place.film().join("project.json");
    let mut project: Value = place.saved();
    (project["canvas"]["width"], project["canvas"]["height"]) = (json!(shape.0), json!(shape.1));
    std::fs::write(file, project.to_string()).unwrap();
    let clip = place.path().join("shot.mp4");
    magenta(&clip, shape);
    let app = place.on_the_timeline(&clip);
    (place, app)
}

#[test]
fn a_new_size_of_the_window_keeps_the_picture_in_shape() {
    for shape in [TALL, WIDE] {
        let (_place, mut app) = project(shape);
        let mut wrong = Vec::new();
        let sizes = [
            (1210, 700),
            (1900, 1000),
            (1200, 1000),
            (1201, 903),
            (1700, 700),
        ];
        let mut before = (1440, 900);
        for (index, (width, height)) in sizes.into_iter().cycle().take(15).enumerate() {
            for part in 1..=STEPS {
                let step = |from: usize, to: usize| (from * (STEPS - part) + to * part) / STEPS;
                app.resize(step(before.0, width), step(before.1, height));
            }
            before = (width, height);
            if let Err(why) = fits(&mut app, shape, INSET) {
                wrong.push(format!("{index}, {width} x {height}: {why}"));
                app.picture(&format!("framed-{}-{index}", shape.0));
            }
        }
        assert!(wrong.is_empty(), "{shape:?}\n{}", wrong.join("\n"));
    }
}

#[test]
fn the_frame_under_the_pointer_shows_whole() {
    let (place, mut app) = project(WIDE);
    let mut wrong = Vec::new();
    for (name, shape) in [("tall", TALL), ("wide", WIDE)] {
        let clip = place.path().join(format!("{name}.mp4"));
        magenta(&clip, shape);
        import(&mut app, &[&clip]);
        for (width, height) in [(1700, 800), (1200, 1000)] {
            app.resize(width, height);
            let tile = app.place(&format!("{name}.mp4, 0:02"));
            app.pointer("move", At(tile.0, tile.1 - 20.0), 0, "");
            app.until("the frame", |app| !app.state_now()["glimpse"].is_null());
            if let Err(why) = fits(&mut app, shape, INSET) {
                wrong.push(format!("{name}, {width} x {height}: {why}"));
            }
            app.picture(&format!("under-pointer-{name}-{width}"));
            let viewer = app.place("Viewer");
            app.pointer("move", viewer, 0, "");
            app.until("the timeline", |app| app.state_now()["glimpse"].is_null());
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The playhead's layer lies above everything.
fn has_line_over_the_library(app: &mut App) -> bool {
    let library = sides_of(app, "Library");
    let shot = app.pixels();
    let row = (library[3] - 4.0) as u32;
    let mut across = library[0] as u32..library[2] as u32;
    across.any(|x| shot.get_pixel(x, row).0[0] > 200)
}

fn shows_zoomed(app: &mut App, shape: (f64, f64), factor: f64) {
    let [left, top, right, bottom] = sides_of(app, "Preview");
    let centre = ((left + right) / 2.0, (top + bottom) / 2.0);
    let (half_width, half_height) = (shape.0 * factor / 2.0, shape.1 * factor / 2.0);
    let asked = [
        (centre.0 - half_width).max(left),
        (centre.1 - half_height).max(top),
        (centre.0 + half_width).min(right),
        (centre.1 + half_height).min(bottom),
    ];
    shows_at(app, asked).unwrap_or_else(|why| panic!("{factor} of {shape:?}: {why}"));
}

#[test]
fn the_picture_follows_the_panels_and_the_full_screen() {
    for shape in [TALL, WIDE] {
        let (_place, mut app) = project(shape);
        let mut wrong = Vec::new();
        let mut look = |app: &mut App, what: &str, inset: f64| {
            if let Err(why) = fits(app, shape, inset) {
                wrong.push(format!("{what}: {why}"));
            }
            app.picture(&format!("framed-{}-{what}", shape.0));
        };
        for (divider, by) in [
            ("Library width", (37.3, 0.0)),
            ("Timeline height", (0.0, 41.6)),
        ] {
            let from = app.place(divider);
            app.drag(from, At(from.0 + by.0, from.1 + by.1), "");
            look(&mut app, divider, INSET);
        }
        let timeline = json!({ "do": "menu", "menu": "View", "item": "Timeline" });
        app.tell(timeline.clone());
        look(&mut app, "without the timeline", INSET);
        assert!(!has_line_over_the_library(&mut app));
        app.tell(timeline);
        look(&mut app, "with the timeline", INSET);
        for (view, key) in [
            ("Timeline", "alt+cmd+3"),
            ("Chat", "alt+cmd+1"),
            ("Edit", "alt+cmd+2"),
        ] {
            app.key(key);
            assert_eq!(app.state()["view"], view);
            look(&mut app, view, INSET);
        }
        for (size, zoom) in [("50 %", 0.5), ("100 %", 1.0), ("Fit", 0.0)] {
            app.press("Preview size");
            app.press(size);
            app.picture(&format!("zoomed-{}-{zoom}", shape.0));
            if zoom > 0.0 {
                let scale = f64::from(app.pixels().width()) / app.number_in("/window/0");
                shows_zoomed(&mut app, shape, zoom / scale);
            }
        }
        app.press("Full screen");
        look(&mut app, "full", 0.0);
        app.key("escape");
        look(&mut app, "back", INSET);
        assert!(wrong.is_empty(), "{shape:?}\n{}", wrong.join("\n"));
    }
}

#[test]
fn a_tall_media_shows_its_middle_on_its_tile_and_whole_when_opened() {
    let (place, mut app) = project(WIDE);
    let clip = place.path().join("tall.mp4");
    let middle = "drawbox=y=160:h=320:c=magenta:t=fill";
    film_of(&clip, &format!("color=black:s=360x640:r=30:d=2,{middle}"));
    import(&mut app, &[&clip]);
    let tile = sides_of(&mut app, "tall.mp4, 0:02");
    let shot = app.pixels();
    let across = ((tile[0] + tile[2]) / 2.0) as u32;
    for down in [4.0, 36.0, 66.0] {
        let pixel = shot.get_pixel(across, (tile[1] + down) as u32);
        assert!(is_footage(pixel), "{down} below the top of the tile");
    }

    app.double_click(At((tile[0] + tile[2]) / 2.0, tile[1] + 36.0));
    app.until("the media", |app| !app.state_now()["source"].is_null());
    app.picture("opened");
    let [left, top, right, bottom] = sides_of(&mut app, "Preview");
    let height = bottom - top - 2.0 * INSET;
    let (centre, half) = ((left + right) / 2.0, height * TALL.0 / TALL.1 / 2.0);
    let [quarter, below] = [0.25, 0.75].map(|part| top + INSET + height * part);
    let asked = [centre - half, quarter, centre + half, below];
    let seen = footage_in(&mut app, "Preview").expect("the media in the viewer");
    let mut pairs = seen.iter().zip(&asked);
    let is_near = pairs.all(|(seen, asked)| (seen - asked).abs() <= OUTLINE);
    assert!(is_near, "the middle is at {seen:?}, not {asked:?}");
    let strip = sides_of(&mut app, "The whole media");
    let seen = footage_in(&mut app, "The whole media").expect("the media in its strip");
    assert!(seen[3] - seen[1] >= strip[3] - strip[1] - 2.0, "{seen:?}");
}

#[test]
fn both_edges_of_a_tall_clip_show_whole_while_it_slips() {
    let (_place, mut app) = project(TALL);
    app.key("c");
    for frame in [20.0, 40.0] {
        let cut = app.on_lane("V1", frame);
        app.click(cut);
    }
    app.key("y");
    let (from, to) = (app.on_lane("V1", 30.0), app.on_lane("V1", 20.0));
    app.pull(from, to, "");
    app.until("both edges", |app| app.state()["stills"].is_array());
    app.picture("slip-tall");
    let viewer = sides_of(&mut app, "Preview");
    let seen = footage_in(&mut app, "Viewer").expect("the footage");
    let (width, height) = (viewer[2] - viewer[0], viewer[3] - viewer[1]);
    let widest = width / 2.0 + height * TALL.0 / TALL.1;
    assert!(seen[2] - seen[0] <= widest, "{seen:?} in {viewer:?}");
    assert!(seen[3] <= viewer[3] - INSET, "{seen:?} in {viewer:?}");
}

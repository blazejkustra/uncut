//! The Export sheet: what is chosen in it is what the exporter is asked for, and exports run on
//! when it is closed.

use std::time::{Duration, Instant};

use image::imageops::crop_imm;
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::real::Place;

pub fn sheet() -> App {
    let mut app = App::start(&["--sample", "film", "--size", "1440x900"]);
    app.press("Export");
    app
}

/// The sheet comes after everything it lies over.
fn press_last(app: &mut App, start: &str) {
    let node = last(app, start);
    app.click(middle(&node));
}

fn last(app: &mut App, start: &str) -> Value {
    let named = |node: &Value| {
        node["name"]
            .as_str()
            .is_some_and(|name| name.starts_with(start))
    };
    let nodes = app.tree();
    nodes.into_iter().rfind(named).expect(start)
}

fn pick(app: &mut App, select: &str, choice: &str) {
    press_last(app, select);
    app.press(choice);
}

fn names(app: &mut App, start: &str) -> Vec<String> {
    let nodes = app.tree();
    let names = nodes.iter().filter_map(|node| node["name"].as_str());
    let wanted = names.filter(|name| name.starts_with(start));
    wanted.map(str::to_string).collect()
}

fn job(app: &mut App, index: usize) -> Value {
    app.state()["exports"][index].clone()
}

pub fn wait_for(app: &mut App, index: usize, phase: &str) -> Value {
    wait_until(app, index, |job| job["phase"] == phase)
}

fn started(app: &mut App, index: usize) -> Value {
    wait_until(app, index, |job| !job.is_null())
}

fn wait_until(app: &mut App, index: usize, is_so: impl Fn(&Value) -> bool) -> Value {
    let begun = Instant::now();
    loop {
        let job = job(app, index);
        if is_so(&job) {
            return job;
        }
        assert!(begun.elapsed() < Duration::from_secs(20), "{job}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn what_is_chosen_is_what_the_exporter_is_asked_for() {
    let mut app = sheet();
    app.picture("export");
    app.until("a size", |app| {
        app.says("1920×1080, 30 fps, H.264. About 17 MB.")
    });
    pick(&mut app, "Loudness, Normal, −14 LUFS", "Quieter, −16 LUFS");
    app.press("Custom");
    app.picture("export-custom");
    pick(&mut app, "Codec, H.264", "ProRes 4444, a master");
    app.press("Transparent background");
    pick(&mut app, "Size, 1920×1080, as Standard", "1280×720");
    pick(&mut app, "Frame rate, 30 fps", "24 fps");
    app.press("Back to the qualities");
    app.picture("export-master");
    app.key("cmd+return");
    let job = started(&mut app, 0);
    assert_eq!(job["output"], "/Users/you/Movies/Croatia, day four.mov");
    assert_eq!(job["codec"], "prores4444");
    assert_eq!(job["alpha"], true);
    assert_eq!((&job["width"], &job["fps"]), (&json!(1280.0), &json!(24.0)));
    assert_eq!(job["targetLufs"], -16.0);
}

#[test]
fn a_part_is_exported_with_the_handles_or_the_marks() {
    let mut app = App::start(&["--sample", "film", "--size", "1440x900"]);
    let shot = app.on_lane("V1", 150.0);
    app.click(shot);
    app.press("Export");
    pick(&mut app, "Range, Whole timeline", "Selected clips");
    let start = app.find_role("AXSlider", "Start");
    let end = app.find_role("AXSlider", "End");
    assert_eq!(start["value"], "00:00:03:15");
    assert_eq!(end["value"], "00:00:07:00");
    let from = middle(&end);
    app.drag(from, At(from.0 + 116.0, from.1), "");
    assert!(app.find("Range, Custom").is_some());
    app.picture("export-range");
    app.key("cmd+return");
    let range = started(&mut app, 0)["range"].clone();
    assert_eq!(range["from"], 105.0);
    let to = range["to"].as_f64().unwrap();
    assert!((367.0..=368.0).contains(&to), "{to}");
}

#[test]
fn an_export_runs_on_when_the_sheet_is_closed_and_waits_for_the_one_before() {
    let mut app = sheet();
    press_last(&mut app, "High, 1080p");
    app.key("cmd+return");
    wait_for(&mut app, 0, "rendering");
    press_last(&mut app, "Draft, 720p");
    let name = app.place("File name");
    app.click(name);
    app.key("cmd+a");
    app.write("Rough");
    app.key("return");
    assert_eq!(started(&mut app, 1)["phase"], "queued");
    app.picture("export-queue");
    app.key("escape");
    assert_eq!(app.state()["sheet"], false);
    assert_eq!(names(&mut app, "Export, ").len(), 1);
    app.picture("export-in-title-bar");
    app.key("cmd+w");
    app.until("in the list", |app| app.says("Exporting, "));
    app.picture("export-of-a-closed-project");
    app.press("Continue");
    press_last(&mut app, "Export, ");
    app.press("Stop Croatia, day four.mp4");
    wait_for(&mut app, 0, "cancelled");
    let rough = wait_for(&mut app, 1, "done");
    assert_eq!(rough["output"], "/Users/you/Movies/Rough.mp4");
    assert_eq!(app.state()["toast"], "Rough.mp4 is saved");
    app.picture("export-saved");
    assert!(app.find("Cancel").is_none() && app.find("Close").is_some());
    app.press("Clear Rough.mp4");
    assert!(names(&mut app, "Rough.mp4, ").is_empty());
}

#[test]
fn the_dock_and_a_logout_wait_for_the_answer_while_an_export_runs() {
    let mut app = sheet();
    press_last(&mut app, "High, 1080p");
    app.key("cmd+return");
    wait_for(&mut app, 0, "rendering");
    app.key("escape");
    app.ask_to_quit_from_outside();
    app.until("the question", |app| app.says("Quit Uncut?"));
    app.picture("quit-from-the-dock");
    app.press("Cancel");
    app.until("no question", |app| !app.says("Quit Uncut?"));
    app.press("Play");
    app.until("it plays", |app| app.state_now()["playing"] == true);
    app.ask_to_quit_from_outside();
    assert!(app.press_and_quit("Stop and quit"));
}

#[test]
fn a_file_that_is_there_is_replaced_only_when_asked() {
    let mut app = sheet();
    press_last(&mut app, "Draft, 720p");
    app.key("cmd+return");
    wait_for(&mut app, 0, "done");
    app.key("cmd+return");
    assert!(job(&mut app, 1).is_null());
    let refused = "Croatia, day four.mp4 already exists in that folder.";
    assert!(app.find(refused).is_some());
    app.picture("export-exists");
    app.press("Replace it");
    wait_for(&mut app, 1, "done");
}

#[test]
fn a_failed_export_says_why() {
    let mut app = App::start(&["--sample", "film", "--fault", "export"]);
    app.press("Export");
    app.key("cmd+return");
    wait_for(&mut app, 0, "failed");
    let why = "The disk is full. Free some space, then export again.";
    assert_eq!(
        names(&mut app, "Croatia, day four.mp4, ")[0],
        format!("Croatia, day four.mp4, {why}")
    );
    app.picture("export-failed");
    app.key("escape");
    let told = format!("Croatia, day four.mp4 wasn't exported. {why}");
    assert_eq!(app.state()["toast"], told);
}

#[test]
fn what_a_video_does_not_have_cannot_be_chosen() {
    let mut app = sheet();
    for name in ["Captions, Burned in", "Subtitles file, None", "Motion blur"] {
        let control = app.find(name).unwrap();
        let help = control["help"].as_str().unwrap_or_default();
        assert!(help.starts_with("Unavailable."), "{control}");
    }
    let name = app.place("File name");
    app.click(name);
    app.key("cmd+a");
    app.key("delete");
    let export = last(&mut app, "Export");
    assert_eq!(export["help"], "Unavailable. Give the file a name");
    app.key("cmd+return");
    assert!(job(&mut app, 0).is_null());
}

#[test]
fn the_sheet_names_a_font_that_is_not_here_and_what_is_used_instead() {
    let place = Place::new();
    let mut project = place.saved();
    let title = json!({
        "id": "title", "type": "text", "text": "Hello", "start": 0, "duration": 60,
        "style": { "preset": "text.title", "font": "Nowhere Sans" },
    });
    project["tracks"][0]["items"] = json!([title]);
    std::fs::write(place.film().join("project.json"), project.to_string()).unwrap();
    let mut app = place.open();
    app.press("Export");
    app.until("the font", |app| {
        let mut lines = names(app, "").into_iter();
        lines.any(|line| line.contains("\"Nowhere Sans\"") && line.contains("falls back to Inter"))
    });
    app.picture("export-missing-font");
}

/// What the line under the sheet promises, in megabytes. None until it is measured.
fn promised(app: &mut App) -> Option<f64> {
    let mut lines = names(app, "").into_iter();
    let line = lines.find(|line| line.contains("0, 30 fps, ")).unwrap();
    let (_, size) = line.rsplit_once("About ")?;
    Some(size.trim_end_matches(" MB.").parse().unwrap())
}

fn measured(app: &mut App) -> f64 {
    app.until("a measured size", |app| promised(app).is_some());
    promised(app).unwrap()
}

fn assert_kept(promise: f64, saved: &Value) {
    let bytes = std::fs::metadata(saved["output"].as_str().unwrap()).unwrap();
    let real = bytes.len() as f64 / 1e6;
    assert!(
        (promise / real - 1.0).abs() < 0.15,
        "{promise} of {real} MB"
    );
}

/// With the playhead where all of its letters are there.
fn add_title(app: &mut App) {
    app.press("Titles");
    app.press("Add big title at the playhead");
    app.press("Time");
    app.key("cmd+a");
    app.write("0:01");
    app.key("return");
}

fn sheets_picture(app: &mut App) -> RgbaImage {
    let node = app.find_role("AXImage", "Picture");
    let window = app.state()["window"][0].as_f64().unwrap();
    let pixels = app.pixels();
    let scale = f64::from(pixels.width()) / window;
    let side = |name: &str| (node[name].as_f64().unwrap() * scale) as u32;
    let (x, y) = (side("x"), side("y"));
    crop_imm(&pixels, x, y, side("width"), side("height")).to_image()
}

/// Whether the sheet's picture has the white letters of a title.
fn has_title(app: &mut App) -> bool {
    let picture = sheets_picture(app);
    let is_white = |pixel: &&Rgba<u8>| pixel.0[..3].iter().all(|part| *part > 230);
    picture.pixels().filter(is_white).count() > 700
}

#[test]
fn the_sheet_shows_the_film_as_it_will_be_and_promises_its_size() {
    let place = Place::new();
    let mut empty = place.open();
    assert_eq!(empty.find("End time").unwrap()["value"], "00:00:00:00");
    empty.quit();
    let mut app = place.with_footage("mandelbrot=s=1920x1080:r=30");
    add_title(&mut app);
    app.press("Export");
    app.until("the title", has_title);
    let promise = measured(&mut app);
    app.picture("export-real-frame");
    let before = sheets_picture(&mut app);
    let start = middle(&app.find_role("AXSlider", "Start"));
    app.drag(start, At(start.0 + 300.0, start.1), "");
    app.until("the frame at the handle", |app| {
        sheets_picture(app) != before && has_title(app)
    });
    app.picture("export-frame-at-the-handle");
    pick(&mut app, "Range, Custom", "Whole timeline");
    app.until("the size of all of it", |app| {
        promised(app) == Some(promise)
    });
    app.key("cmd+return");
    let saved = wait_for(&mut app, 0, "done");
    assert_kept(promise, &saved);
}

#[test]
fn a_transparent_film_shows_as_one_and_weighs_what_the_sheet_says() {
    let place = Place::new();
    let mut app = place.open();
    add_title(&mut app);
    app.press("Export");
    app.press("Custom");
    pick(&mut app, "Codec, H.264", "ProRes 4444, a master");
    app.press("Transparent background");
    pick(&mut app, "Size, 1920×1080, as Standard", "1280×720");
    app.until("the squares", |app| {
        sheets_picture(app).get_pixel(8, 8).0[0] > 40 && has_title(app)
    });
    let promise = measured(&mut app);
    app.picture("export-transparent");
    app.key("cmd+return");
    let saved = wait_for(&mut app, 0, "done");
    assert_kept(promise, &saved);
}

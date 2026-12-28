//! The app as people get it: its own service, its own player, and files on the disk.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use uncut_store::{NewProject, Projects, Recents};

use crate::app::{App, At, middle};

/// The folder of a test: the app's data, one project "Film" and the files it is made of.
pub struct Place {
    folder: tempfile::TempDir,
}

pub fn make(arguments: &[&str], output: &Path) {
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(["-threads", "2", "-filter_threads", "2"])
        .args(arguments)
        .arg(output)
        .status();
    assert!(made.expect("ffmpeg is installed").success());
}

/// Four seconds of a picture, as a filter of ffmpeg, with a steady tone of 440 Hz.
pub fn footage(path: &Path, picture: &str) -> PathBuf {
    let tone = "sine=f=440:r=48000:d=4";
    let inputs = ["-f", "lavfi", "-i", picture, "-f", "lavfi", "-i", tone];
    let video = [
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
    ];
    let sound = ["-c:a", "aac", "-shortest"];
    make(&[&inputs[..], &video[..], &sound[..]].concat(), path);
    path.to_path_buf()
}

impl Place {
    pub fn new() -> Self {
        let place = Self {
            folder: tempfile::tempdir().unwrap(),
        };
        let modules = uncut_server::modules(None).unwrap();
        let recents = Recents::in_folder(&place.data());
        let projects = Projects::new(Arc::new(modules), recents);
        projects
            .create(&NewProject::new(place.path(), "Film"))
            .unwrap();
        place
    }

    pub fn path(&self) -> PathBuf {
        self.folder.path().canonicalize().unwrap()
    }

    pub fn data(&self) -> PathBuf {
        self.path().join("data")
    }

    pub fn film(&self) -> PathBuf {
        self.path().join("Film.uncut")
    }

    /// Moving bars with a tone.
    pub fn clip(&self, name: &str, seconds: u32) -> PathBuf {
        static MAKING: Mutex<()> = Mutex::new(());
        let made = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bars-{seconds}.mp4"));
        let making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
        if !made.is_file() {
            let half = made.with_extension("half.mp4");
            Self::make_clip(&half, seconds);
            fs::rename(half, &made).unwrap();
        }
        drop(making);
        let path = self.path().join(name);
        fs::copy(made, &path).unwrap();
        path
    }

    fn make_clip(path: &Path, seconds: u32) {
        let picture = format!("testsrc2=s=640x360:r=30:d={seconds}");
        let sound = format!("sine=f=440:r=48000:d={seconds}");
        make(
            &[
                "-f",
                "lavfi",
                "-i",
                &picture,
                "-f",
                "lavfi",
                "-i",
                &sound,
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ],
            path,
        );
    }

    pub fn open(&self) -> App {
        App::start(&[
            self.film().to_str().unwrap(),
            "--data",
            self.data().to_str().unwrap(),
        ])
    }

    fn welcome(&self) -> App {
        App::start(&["--data", self.data().to_str().unwrap()])
    }

    /// The project with a video of so many seconds on the main track.
    pub fn with_clip(&self, seconds: u32) -> App {
        let clip = self.clip("shot.mp4", seconds);
        self.on_the_timeline(&clip)
    }

    pub fn on_the_timeline(&self, clip: &Path) -> App {
        let mut app = self.open();
        import(&mut app, &[clip]);
        app.press("Add shot.mp4 to the end of the main track");
        app.until("on the timeline", |app| clips(app, "V1").len() == 1);
        let lane = app.on_lane("V1", 0.0);
        app.pointer("move", lane, 0, "");
        app
    }

    /// The same with this picture, as a filter of ffmpeg, and a steady tone.
    pub fn with_footage(&self, picture: &str) -> App {
        let clip = footage(&self.path().join("shot.mp4"), picture);
        self.on_the_timeline(&clip)
    }

    pub fn saved(&self) -> Value {
        let text = fs::read_to_string(self.film().join("project.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn is_locked(&self) -> bool {
        self.film().join(".cache/open.lock").exists()
    }
}

pub fn import(app: &mut App, files: &[&Path]) {
    let at = app.place("Viewer");
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": files }));
    let last = files.last().unwrap().file_stem().unwrap();
    let last = last.to_str().unwrap().to_string();
    app.until("imported", |app| {
        app.says(&last) && app.state()["importing"].is_null()
    });
}

pub fn clips(app: &mut App, number: &str) -> Vec<Value> {
    let state = app.state();
    let lanes = state["lanes"].as_array().cloned().unwrap_or_default();
    let lane = lanes.iter().find(|lane| lane["number"] == number);
    lane.and_then(|lane| lane["clips"].as_array().cloned())
        .unwrap_or_default()
}

pub fn spans(app: &mut App, number: &str) -> Vec<(f64, f64)> {
    let clips = clips(app, number);
    let number = |clip: &Value, field: &str| clip[field].as_f64().unwrap();
    clips
        .iter()
        .map(|clip| (number(clip, "start"), number(clip, "duration")))
        .collect()
}

/// The lengths of the main track's items in the file.
fn saved_lengths(project: &Value) -> Vec<f64> {
    let tracks = project["tracks"].as_array().unwrap();
    let main = tracks.iter().find(|track| track["role"] == "main");
    let items = main.expect("a main track")["items"].as_array().unwrap();
    items
        .iter()
        .map(|item| item["duration"].as_f64().unwrap())
        .collect()
}

fn drawn(app: &mut App) -> f64 {
    app.tell(json!({ "do": "state" }))["player"]["drawn"]
        .as_f64()
        .unwrap()
}

/// The middle of the first control whose name begins with that.
pub fn named(app: &mut App, start: &str) -> At {
    let is_it = |node: &Value| {
        let name = node["name"].as_str();
        name.is_some_and(|name| name.starts_with(start))
    };
    let node = app.tree().into_iter().find(is_it);
    middle(&node.unwrap_or_else(|| panic!("nothing begins with {start:?}")))
}

/// Whether the middle of the viewer shows more than one colour.
pub fn has_picture(app: &mut App) -> bool {
    let at = app.place("Viewer");
    let window = app.state()["window"][0].as_f64().unwrap();
    let pixels = app.pixels();
    let scale = f64::from(pixels.width()) / window;
    let mut colours = std::collections::HashSet::new();
    for step in -40..40 {
        let x = (at.0 + f64::from(step) * 5.0) * scale;
        let pixel = pixels.get_pixel(x as u32, (at.1 * scale) as u32);
        colours.insert(pixel.0.map(|part| part / 32));
    }
    colours.len() > 3
}

#[test]
fn footage_is_dropped_played_and_there_again_after_a_restart() {
    let place = Place::new();
    let mut app = place.with_clip(6);
    assert_eq!(spans(&mut app, "V1"), [(0.0, 180.0)]);
    app.until("a picture", has_picture);
    app.picture("real-first-clip");
    let before = drawn(&mut app);
    app.key("space");
    app.until("two seconds in", |app| app.number("frame") > 60.0);
    assert_eq!(app.state()["playing"], true);
    assert!(app.keeps_the_display_on());
    app.key("space");
    app.until("still", |app| app.state()["playing"] == false);
    app.until("the display may sleep", |app| !app.keeps_the_display_on());
    let pictures = drawn(&mut app) - before;
    assert!(pictures > 40.0, "{pictures} pictures in two seconds");
    assert!(app.quit(), "it ended with an error");
    assert!(!place.is_locked());
    let mut app = place.welcome();
    app.press("Continue");
    app.until("open", |app| !app.state()["project"].is_null());
    assert_eq!(spans(&mut app, "V1"), [(0.0, 180.0)]);
    app.until("a picture", has_picture);
}

#[test]
fn files_dropped_on_the_lanes_land_there_as_one_edit() {
    let place = Place::new();
    let clip = place.clip("shot.mp4", 2);
    let mut app = place.open();
    let at = app.on_lane("V1", 20.0);
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": [clip] }));
    app.until("on the lane", |app| clips(app, "V1").len() == 1);
    app.key("cmd+z");
    app.until("gone", |app| clips(app, "V1").is_empty());
    assert_eq!(place.saved()["media"], json!([]));
    app.key("shift+cmd+z");
    app.until("back", |app| clips(app, "V1").len() == 1);
}

#[test]
fn every_edit_is_in_the_file_at_once_and_undone_one_by_one() {
    let place = Place::new();
    let mut app = place.with_clip(6);
    let mut lengths = vec![saved_lengths(&place.saved())];
    let mut step = |app: &mut App, name: &str, edit: &mut dyn FnMut(&mut App), whole: &[f64]| {
        edit(app);
        app.until(name, |_| saved_lengths(&place.saved()) == whole);
        lengths.push(whole.to_vec());
    };
    let split = &mut |app: &mut App| {
        let at = app.on_lane("V1", 60.0);
        app.click(at);
        app.key("home");
        app.key("shift+right");
        app.key("shift+right");
        app.key("s");
    };
    step(&mut app, "split", split, &[60.0, 120.0]);
    let trim = &mut |app: &mut App| {
        let at = app.on_lane("V1", 180.0);
        let by = 30.0 * app.number("perFrame");
        app.drag(At(at.0 - 3.0, at.1), At(at.0 - 3.0 - by, at.1), "cmd");
    };
    step(&mut app, "trimmed", trim, &[60.0, 90.0]);
    let swap = &mut |app: &mut App| {
        let (from, to) = (app.on_lane("V1", 20.0), app.on_lane("V1", 130.0));
        app.drag(from, to, "");
    };
    step(&mut app, "moved", swap, &[90.0, 60.0]);
    let duplicate = &mut |app: &mut App| {
        let at = app.on_lane("V1", 180.0);
        app.click(at);
        app.key("cmd+d");
    };
    step(&mut app, "duplicated", duplicate, &[90.0, 60.0, 60.0]);
    let delete = &mut |app: &mut App| {
        let at = app.on_lane("V1", 100.0);
        app.click(at);
        app.key("delete");
    };
    step(&mut app, "deleted", delete, &[60.0, 60.0]);
    let whole = place.saved();
    for before in lengths.iter().rev().skip(1) {
        app.key("cmd+z");
        app.until("undone", |_| saved_lengths(&place.saved()) == *before);
    }
    for after in &lengths[1..] {
        app.key("shift+cmd+z");
        app.until("done again", |_| saved_lengths(&place.saved()) == *after);
    }
    assert_eq!(place.saved(), whole);
}

#[test]
fn an_older_version_is_looked_at_and_restored() {
    let place = Place::new();
    let mut app = place.with_clip(4);
    let at = app.on_lane("V1", 30.0);
    app.click(at);
    app.key("delete");
    app.until("deleted", |_| saved_lengths(&place.saved()).is_empty());
    app.press("Inspector");
    app.press("History");
    app.until("listed", |app| app.says("Add shot.mp4 to the timeline"));
    app.picture("real-history");
    let row = named(&mut app, "Add shot.mp4 to the timeline");
    app.click(row);
    app.until("shown", |app| app.state()["shownEnd"] == 120.0);
    assert!(saved_lengths(&place.saved()).is_empty());
    assert!(app.says("Add shot.mp4 to the timeline"));
    app.picture("history-earlier-version");
    app.press("Back to now");
    app.until("now", |app| app.state()["shownEnd"] != 120.0);
    assert!(app.find("Back to now").is_none());
    let row = named(&mut app, "Add shot.mp4 to the timeline");
    app.click(row);
    app.until("shown again", |app| app.state()["shownEnd"] == 120.0);
    app.press("Restore this version");
    app.until("restored", |_| saved_lengths(&place.saved()) == [120.0]);
    app.key("cmd+z");
    app.until("undone", |_| saved_lengths(&place.saved()).is_empty());
}

#[test]
fn a_project_at_rest_draws_nothing() {
    let place = Place::new();
    place.with_clip(4).quit();
    let mut app = place.open();
    app.until("a picture", has_picture);
    app.rests(3.0);
}

#[test]
fn quitting_while_it_plays_leaves_the_project_whole() {
    let place = Place::new();
    let mut app = place.with_clip(6);
    let before = place.saved();
    app.key("space");
    app.until("on its way", |app| app.number("frame") > 5.0);
    assert!(app.quit());
    assert_eq!(place.saved(), before);
    assert!(!place.is_locked());
}

#[test]
fn quitting_during_an_import_leaves_a_project_that_opens() {
    let place = Place::new();
    let files: Vec<_> = (0..6)
        .map(|index| place.clip(&format!("shot-{index}.mp4"), 3))
        .collect();
    let mut app = place.open();
    let at = app.place("Viewer");
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": files }));
    assert!(app.quit());
    assert!(!place.is_locked());
    let count = place.saved()["media"].as_array().unwrap().len();
    assert!(count == 0 || count == 6, "{count} of 6");
    let mut app = place.open();
    assert_eq!(app.state()["project"]["name"], "Film");
}

/// The programs that work on files of this folder.
fn programs_at(folder: &Path) -> Vec<String> {
    let all = Command::new("ps")
        .args(["-A", "-ww", "-o", "command="])
        .output();
    let all = String::from_utf8_lossy(&all.unwrap().stdout).into_owned();
    let folder = folder.to_str().unwrap();
    let ours = all.lines().filter(|line| line.contains(folder));
    ours.filter(|line| line.contains("ffmpeg"))
        .map(str::to_string)
        .collect()
}

#[test]
fn quitting_while_programs_work_for_the_window_leaves_none() {
    let place = Place::new();
    let long = place.clip("long.mp4", 900);
    let mut app = place.open();
    let at = app.place("Viewer");
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": [long] }));
    app.until("a program at work", |_| {
        !programs_at(&place.path()).is_empty()
    });
    assert!(app.quit());
    assert_eq!(programs_at(&place.path()), Vec::<String>::new());
}

#[test]
fn a_kill_right_after_an_edit_loses_nothing_that_was_shown() {
    let place = Place::new();
    let mut app = place.with_clip(4);
    app.key("home");
    app.key("shift+right");
    app.key("s");
    app.until("split", |app| clips(app, "V1").len() == 2);
    app.kill();
    let mut app = place.open();
    assert_eq!(spans(&mut app, "V1"), [(0.0, 30.0), (30.0, 90.0)]);
    app.key("cmd+z");
    app.until("undone", |app| clips(app, "V1").len() == 1);
}

#[test]
fn a_file_that_is_gone_is_named_in_the_viewer() {
    let place = Place::new();
    let app = place.with_clip(2);
    assert!(app.quit());
    fs::remove_file(place.path().join("shot.mp4")).unwrap();
    let mut app = place.open();
    app.until("named", |app| {
        app.state()["notes"].to_string().contains("shot")
    });
    app.picture("real-missing-file");
}

#[test]
fn an_export_from_the_sheet_becomes_a_file() {
    let place = Place::new();
    let mut app = place.with_clip(2);
    app.press("Export");
    let draft = named(&mut app, "Draft, ");
    app.click(draft);
    app.key("cmd+return");
    app.until("exported", |app| {
        app.state()["exports"][0]["phase"] == "done"
    });
    assert_eq!(app.state()["toast"], "Film.mp4 is saved");
    app.picture("real-export");
    app.key("escape");
    app.until("the sheet is gone", |app| app.state()["sheet"] == false);
    app.picture("export-saved");
    app.resize(960, 640);
    app.picture("export-saved-small");
    let output = app.state()["exports"][0]["output"].clone();
    let output = Path::new(output.as_str().unwrap());
    assert!(output.ends_with("Movies/Film.mp4"), "{output:?}");
    assert!(fs::metadata(output).unwrap().len() > 1000);
}

fn break_file(place: &Place) -> Vec<u8> {
    let mut project = place.saved();
    let mut tracks = project["tracks"].as_array_mut().unwrap().iter_mut();
    let main = tracks.find(|track| track["role"] == "main");
    main.unwrap()["items"][0]["duration"] = "long".into();
    let broken = project.to_string().into_bytes();
    fs::write(place.film().join("project.json"), &broken).unwrap();
    broken
}

const WRONG: &str =
    "The clip \"shot.mp4\" on the track \"Main\": its duration must be a whole number.";

#[test]
fn a_broken_project_opens_at_its_last_good_version_and_keeps_the_broken_file() {
    let place = Place::new();
    drop(place.with_clip(2));
    let good = place.saved();
    let broken = break_file(&place);

    let mut app = place.open();
    app.until("what is wrong", |app| app.says(WRONG));
    assert!(app.state()["project"].is_null());
    assert_eq!(fs::read(place.film().join("project.json")).unwrap(), broken);
    app.picture("broken-real");
    app.press("Open last good version");
    app.until("the project", |app| clips(app, "V1").len() == 1);
    assert_eq!(place.saved(), good);
    let aside = place.film().join("project (broken).json");
    assert_eq!(fs::read(aside).unwrap(), broken);
}

#[test]
fn a_file_broken_beside_the_window_gives_way_to_the_version_that_is_open() {
    let place = Place::new();
    let mut app = place.with_clip(2);
    let good = place.saved();
    let broken = break_file(&place);
    app.until("the trouble", |app| {
        let trouble = app.state()["trouble"].clone();
        trouble.as_str().is_some_and(|why| why.contains(WRONG))
    });
    app.press("See what is wrong with the project file");
    app.press("Keep this version");
    app.until("no trouble", |app| app.state()["trouble"].is_null());
    assert_eq!(place.saved(), good);
    let aside = place.film().join("project (broken).json");
    assert_eq!(fs::read(aside).unwrap(), broken);
}

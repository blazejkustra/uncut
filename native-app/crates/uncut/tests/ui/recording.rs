//! Takes of a drawn Mac, whose screens, camera and microphone nobody owns, and of the fake Argent.

use std::fs;
use std::time::Duration;

use serde_json::{Value, json};

use crate::app::{App, middle};
use crate::real::{clips, import};
use crate::studio::{Studio, named, ready, say};

fn studio(access: &str) -> Studio {
    let argent = crate::studio::helper("fake-argent/argent");
    Studio::new(&json!([]))
        .with("UNCUT_DRAWN_CAPTURE", access)
        .with("ARGENT_BIN", &argent)
}

fn record(app: &mut App) {
    ready(app);
    if app.find("Record").is_none() {
        app.press("Library");
    }
    app.press("Record");
    app.until("the panel", |app| app.says("Screen or window"));
}

fn starting(app: &mut App, name: &str) -> Value {
    let nodes = app.tree().into_iter();
    let mut nodes = nodes.filter(|node| {
        let of = node["name"].as_str();
        of.is_some_and(|of| of.starts_with(name)) && node["role"] == "AXButton"
    });
    nodes.next().unwrap_or_else(|| panic!("no {name}"))
}

fn pick(app: &mut App, select: &str, choice: &str) {
    let at = middle(&starting(app, &format!("{select}, ")));
    app.click(at);
    app.press(choice);
}

fn choose_window(app: &mut App) {
    let at = middle(&starting(app, "Screen or window, "));
    app.click(at);
    app.until("the windows", |app| app.says("Simulator, Cook in Buddy"));
    std::thread::sleep(Duration::from_millis(900));
    app.picture("record-picker");
    app.press("Simulator, Cook in Buddy");
}

/// The bar takes the orders while it is open.
fn until_recorder(app: &mut App, phase: &str) {
    app.until(phase, |app| app.state_now()["recorder"] == phase);
}

fn press_start(app: &mut App) {
    app.press("Start recording");
}

fn seconds(app: &mut App) -> f64 {
    app.state_now()["seconds"].as_f64().unwrap_or_default()
}

fn files(studio: &Studio) -> usize {
    let folder = studio.place.film().join("media/captures");
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.count()
}

#[test]
fn a_window_a_camera_and_a_voice_land_on_the_timeline_together() {
    let studio = studio("allowed");
    let mut app = studio.open();
    record(&mut app);
    choose_window(&mut app);
    pick(&mut app, "Camera", "Drawn camera");
    app.until("the camera", |app| app.says("Where the camera is"));
    std::thread::sleep(Duration::from_millis(700));
    app.picture_now("record-panel");
    press_start(&mut app);
    until_recorder(&mut app, "Countdown(2)");
    app.picture_now("record-count");
    until_recorder(&mut app, "Recording");
    app.until("two seconds", |app| seconds(app) > 2.0);
    app.picture("record-bar");
    app.press("Pause");
    until_recorder(&mut app, "Paused");
    let held = seconds(&mut app);
    std::thread::sleep(Duration::from_millis(600));
    assert!((seconds(&mut app) - held).abs() < 0.05);
    app.press("Go on");
    app.until("another second", |app| seconds(app) > held + 1.0);
    app.press("Stop and keep it");
    app.until("the take", |app| {
        let state = app.state_now();
        state["selected"].as_array().is_some_and(|it| it.len() == 3)
    });
    app.picture("record-placed");
    let project = studio.place.saved();
    let items = project["tracks"].as_array().unwrap().iter();
    let items: Vec<_> = items
        .flat_map(|it| it["items"].as_array().unwrap())
        .collect();
    assert_eq!(items.len(), 3);
    let first = (&items[0]["start"], &items[0]["duration"]);
    assert!(
        items
            .iter()
            .all(|it| (&it["start"], &it["duration"]) == first)
    );
    assert!(first.1.as_f64().unwrap() > 85.0, "{}", first.1);
    app.key("cmd+z");
    app.until("undone", |app| app.selected().is_empty());
}

#[test]
fn a_voice_is_recorded_while_the_project_plays_and_a_cancelled_one_leaves_nothing() {
    let studio = studio("unasked");
    let clip = studio.place.clip("shot.mp4", 12);
    let mut app = studio.open();
    ready(&mut app);
    import(&mut app, &[&clip]);
    app.press("Add shot.mp4 at the playhead");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    record(&mut app);
    app.until("the question", |app| app.says("Ask macOS"));
    app.picture("record-unasked");
    press_start(&mut app);
    until_recorder(&mut app, "Recording");
    app.press("Cancel, keep nothing");
    app.until("the editor", |app| app.state_now()["project"].is_object());
    app.until("no file", |_| files(&studio) == 0);
    assert!(!app.state()["playing"].as_bool().unwrap());

    app.key("home");
    press_start(&mut app);
    until_recorder(&mut app, "Recording");
    app.until("two seconds", |app| seconds(app) > 2.0);
    app.press("Stop and keep it");
    app.until("the voice", |app| {
        let state = app.state_now();
        state["selected"].as_array().is_some_and(|it| it.len() == 1)
    });
    app.picture("record-voice");
    let state = app.state();
    assert_eq!(state["playing"], false);
    let start = state["item"]["start"].as_f64().unwrap();
    let length = state["item"]["duration"].as_f64().unwrap();
    let frame = state["frame"].as_f64().unwrap();
    assert!(
        (frame - start - length).abs() <= 6.0,
        "{start} + {length}, {frame}"
    );
}

#[test]
fn quitting_asks_first_while_a_voice_is_recorded() {
    let studio = studio("allowed");
    let mut app = studio.open();
    record(&mut app);
    press_start(&mut app);
    until_recorder(&mut app, "Recording");
    app.until("a second", |app| seconds(app) > 1.0);
    app.key("cmd+q");
    app.press("Stop and keep it");
    app.until("the editor", |app| app.state_now()["project"].is_object());
    app.until("the question", |app| app.says("Quit Uncut?"));
    app.picture("quit-recording");
    app.press("Cancel");
    app.until("the voice", |app| app.selected().len() == 1);
}

#[test]
fn a_refusal_of_macos_says_what_to_do() {
    let studio = studio("refused");
    let mut app = studio.open();
    record(&mut app);
    app.until("the words", |app| app.says("Open System Settings"));
    app.picture("record-refused");
    let start = named(&mut app, "Start recording");
    app.click(start);
    assert_eq!(files(&studio), 0);
}

#[test]
fn a_simulator_is_recorded_through_argent() {
    let studio = studio("allowed");
    let mut app = studio.open();
    record(&mut app);
    app.until("the devices", |app| app.says("iPhone 16, Ready"));
    let panel = crate::app::At(150.0, 280.0);
    app.scroll(panel, -2000);
    app.picture("record-devices");
    app.scroll(panel, 150);
    app.press("Search devices");
    app.write("ipad");
    app.until("the iPad alone", |app| {
        app.says("iPad Air, Off") && !app.says("iPhone 16, Ready")
    });
    app.picture("record-devices-search");
    app.key("cmd+a");
    app.key("delete");
    app.until("all of them", |app| app.says("iPhone 16, Ready"));
    app.scroll(panel, -2000);
    app.press("Record iPhone 16");
    app.until("it records", |app| app.find("Stop").is_some());
    app.scroll(panel, -2000);
    app.picture("record-device-runs");
    std::thread::sleep(Duration::from_secs(2));
    app.press("Stop");
    app.until("the take", |app| app.says("is in Media."));
    assert!(app.find("Stop").is_none());
    app.press("Show");
    app.picture("record-device-media");
    assert!(app.find("Record iPhone 16").is_none() && app.says("iPhone 16"));
}

#[test]
fn an_agent_records_the_window_that_the_user_allows() {
    let asked = json!({ "tool": "screen_record", "args": { "source": "Simulator", "seconds": 2 } });
    let studio = Studio::new(&json!([[asked]])).with("UNCUT_DRAWN_CAPTURE", "allowed");
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Record the simulator");
    app.until("the card", |app| app.says("Record \"Simulator\" for 2 s"));
    app.picture("record-agent-asks");
    app.press("Record it");
    until_recorder(&mut app, "Recording");
    app.until("the editor", |app| app.state_now()["project"].is_object());
    app.until("the answer", |_| !studio.results().is_empty());
    let answer = studio.results()[0]["result"].to_string();
    assert!(answer.contains("Cook in Buddy"), "{answer}");
    let project = studio.place.saved();
    assert_eq!(project["media"].as_array().unwrap().len(), 1);
}

#[test]
fn an_agent_starts_the_simulator_that_the_user_allows() {
    let asked = json!({ "device": "iPad Air", "bundleId": "com.example.cook" });
    let boot = || json!({ "tool": "argent_boot", "args": asked });
    let studio = Studio::new(&json!([[boot(), boot(), boot()]]));
    let log = studio.place.path().join("argent.log");
    let studio = studio
        .with("ARGENT_BIN", &crate::studio::helper("fake-argent/argent"))
        .with("FAKE_ARGENT_LOG", log.to_str().unwrap());
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Record the app on an iPad");
    app.until("the card", |app| app.says("Start iPad Air?"));
    app.press("Don't");
    app.until("another card", |app| {
        studio.results().len() == 1 && app.says("Start iPad Air?")
    });
    app.picture("record-agent-boots");
    app.press("Start it");
    app.until("the answers", |_| studio.results().len() == 3);
    let answers = studio.results();
    let said = |at: usize| answers[at]["result"].to_string();
    assert!(
        said(0).contains("didn't want iPad Air started"),
        "{answers:?}"
    );
    assert!(said(1).contains("SIM-IPAD-OFF") && !said(1).contains("already"));
    assert!(said(2).contains("already"), "{answers:?}");
}

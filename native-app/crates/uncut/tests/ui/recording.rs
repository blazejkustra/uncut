//! Takes of a drawn Mac, whose screens, camera and microphone nobody owns, and of the fake Argent.

use std::fs;
use std::time::Duration;

use serde_json::{Value, json};

use crate::app::{App, middle};
use crate::real::{clips, import};
use crate::settings::at_page;
use crate::studio::{Studio, named, ready, say};

const PANEL: crate::app::At = crate::app::At(150.0, 200.0);
const OFFER: &str = "Record a simulator or phone";

fn studio(access: &str) -> Studio {
    let argent = crate::studio::helper("fake-argent/argent");
    Studio::new(&json!([]))
        .with("UNCUT_DRAWN_CAPTURE", access)
        .with("ARGENT_BIN", &argent)
}

/// One press in the settings.
fn add_argent(app: &mut App) {
    at_page(app, "Plugins");
    app.press("Get Argent");
    app.until("it is on", |app| app.find("Remove Argent").is_some());
    app.key("cmd+w");
}

fn to_the_end(app: &mut App) {
    app.scroll(PANEL, -2000);
}

fn choose_phone(app: &mut App, name: &str) {
    app.until("the row", |app| app.says("Simulator or phone, "));
    to_the_end(app);
    pick(app, "Simulator or phone", name);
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
    let names = entries.map(|entry| entry.file_name());
    names
        .filter(|name| !name.to_string_lossy().starts_with('.'))
        .count()
}

#[test]
fn a_window_a_camera_and_a_voice_land_on_the_timeline_together() {
    let studio = studio("allowed");
    let mut app = studio.open();
    record(&mut app);
    choose_window(&mut app);
    pick(&mut app, "Camera", "Drawn camera");
    app.until("the camera", |app| app.says("Camera position"));
    pick(&mut app, "Camera position", "Beside the screen");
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
    let boxes = items.iter().map(|it| &it["transform"]);
    let boxes: Vec<_> = boxes.filter(|it| it.is_object()).collect();
    let [camera, screen] = boxes[..] else {
        panic!("{items:?}");
    };
    assert_eq!((&screen["x"], &screen["w"]), (&json!(0), &camera["x"]));
    let width = camera["x"].as_f64().unwrap() + camera["w"].as_f64().unwrap();
    assert_eq!(width, 1920.0);
    app.key("cmd+z");
    app.until("undone", |app| app.selected().is_empty());
}

#[test]
fn a_mac_without_a_microphone_records_the_rest_until_one_is_plugged_in() {
    let place = tempfile::tempdir().unwrap();
    let unplugged = place.path().join("unplugged");
    fs::write(&unplugged, "").unwrap();
    let studio = studio("allowed").with("UNCUT_DRAWN_UNPLUGGED", unplugged.to_str().unwrap());
    let mut app = studio.open();
    record(&mut app);
    app.until("the row", |app| app.says("Microphone, None found"));
    choose_window(&mut app);
    app.picture("record-no-microphone");
    press_start(&mut app);
    until_recorder(&mut app, "Recording");
    app.until("a second", |app| seconds(app) > 1.2);
    app.press("Stop and keep it");
    app.until("the take", |app| {
        app.state_now()["selected"]
            .as_array()
            .is_some_and(|it| it.len() == 1)
    });
    fs::remove_file(&unplugged).unwrap();
    app.until("the microphone", |app| {
        app.says("Microphone, Drawn microphone")
    });
}

#[test]
fn a_microphone_that_sends_nothing_is_waited_for_by_name() {
    let studio = studio("allowed").with("UNCUT_DRAWN_SILENT", "Microphone");
    let mut app = studio.open();
    record(&mut app);
    press_start(&mut app);
    until_recorder(&mut app, "Waiting(Some(Microphone))");
    assert!(app.says("Waiting for Drawn microphone"));
    app.picture_now("record-waiting");
    app.press("Cancel, keep nothing");
    app.until("the editor", |app| app.state_now()["project"].is_object());
    app.until("no file", |_| files(&studio) == 0);

    press_start(&mut app);
    until_recorder(&mut app, "Waiting(Some(Microphone))");
    app.until("the editor", |app| app.state_now()["project"].is_object());
    app.until("the reason", |app| {
        app.says("Drawn microphone didn't send anything. Another app may be using it.")
    });
    assert_eq!(files(&studio), 0);
}

#[test]
fn a_take_without_the_sound_of_the_mac_says_so() {
    let studio = studio("allowed").with("UNCUT_DRAWN_SILENT", "System");
    let mut app = studio.open();
    record(&mut app);
    app.press("Sound of the Mac");
    press_start(&mut app);
    until_recorder(&mut app, "Recording");
    app.until("a second", |app| seconds(app) > 1.2);
    app.press("Stop and keep it");
    app.until("the voice", |app| {
        app.state_now()["selected"]
            .as_array()
            .is_some_and(|it| it.len() == 1)
    });
    app.until("the news", |app| {
        app.says_now("The sound of the Mac is missing")
    });
    app.picture("record-lost-sound");
}

#[test]
fn a_voice_is_recorded_while_the_project_plays_and_a_cancelled_one_leaves_nothing() {
    let studio = studio("unasked");
    let clip = studio.place.clip("shot.mp4", 12);
    let mut app = studio.open();
    ready(&mut app);
    import(&mut app, &[&clip]);
    app.press("Add shot.mp4 to the end of the main track");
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
    let volume = app.state()["volume"].clone();
    app.press("Mute it meanwhile");
    press_start(&mut app);
    until_recorder(&mut app, "Recording");
    app.until("two seconds", |app| seconds(app) > 2.0);
    assert_eq!(app.state_now()["volume"], 0.0);
    app.press("Stop and keep it");
    app.until("the voice", |app| {
        let state = app.state_now();
        state["selected"].as_array().is_some_and(|it| it.len() == 1)
    });
    app.picture("record-voice");
    let state = app.state();
    assert_eq!(state["playing"], false);
    assert_eq!(state["volume"], volume);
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
    let quits: [fn(&mut App); 2] = [|app| app.key("cmd+q"), |app| app.ask_to_quit_from_outside()];
    for quit in quits {
        record(&mut app);
        press_start(&mut app);
        until_recorder(&mut app, "Recording");
        app.until("a second", |app| seconds(app) > 1.0);
        quit(&mut app);
        app.press("Stop and keep it");
        app.until("the editor", |app| app.state_now()["project"].is_object());
        app.until("the question", |app| app.says("Quit Uncut?"));
        app.picture("quit-recording");
        app.press("Cancel");
        app.until("the voice", |app| app.selected().len() == 1);
        app.key("escape");
    }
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

fn open_picker(app: &mut App) {
    let at = middle(&starting(app, "Screen or window, "));
    app.click(at);
}

fn choose_when_listed(app: &mut App) {
    app.until("the windows", |app| app.says("Simulator, Cook in Buddy"));
    app.press("Simulator, Cook in Buddy");
}

#[test]
fn the_choice_of_a_screen_asks_macos_itself() {
    let studio = studio("unasked");
    let mut app = studio.open();
    record(&mut app);
    open_picker(&mut app);
    app.until("the question", |app| app.says("Ask macOS for the screen"));
    app.picture("record-picker-unasked");
    app.press("Ask macOS for the screen");
    choose_when_listed(&mut app);
    app.until("it is chosen", |app| {
        app.says("Screen or window, Cook in Buddy")
    });
}

#[test]
fn the_choice_of_a_screen_leads_to_system_settings_after_a_no() {
    let studio = studio("refused");
    let mut app = studio.open();
    record(&mut app);
    open_picker(&mut app);
    app.until("the way", |app| app.says("Allow it in System Settings"));
    app.picture("record-picker-refused");
    app.press("Allow it in System Settings");
    choose_when_listed(&mut app);
    app.until("it is chosen", |app| {
        app.says("Screen or window, Cook in Buddy")
    });
}

#[test]
fn uncut_opens_again_when_macos_wants_it() {
    let studio = studio("refused");
    let mut app = studio.open();
    record(&mut app);
    pick(&mut app, "Microphone", "Off");
    app.press("Sound of the Mac");
    app.until("the way", |app| app.says("Open Uncut again"));
    app.scroll(crate::app::At(150.0, 280.0), -200);
    app.picture("record-refused-sound");
    assert!(app.press_and_quit("Open Uncut again"));
}

#[test]
fn an_agent_gets_its_recording_after_the_user_allowed_the_screen() {
    let asked = json!({ "tool": "screen_record", "args": { "source": "Simulator", "seconds": 1 } });
    let studio = Studio::new(&json!([[asked]])).with("UNCUT_DRAWN_CAPTURE", "refused");
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Record the simulator");
    app.until("the card", |app| app.find("Record it").is_some());
    app.press("Record it");
    app.until("the way", |app| app.says("Allow it in System Settings"));
    app.press("Allow it in System Settings");
    choose_when_listed(&mut app);
    until_recorder(&mut app, "Recording");
    app.until("the answer", |_| !studio.results().is_empty());
    let answer = studio.results()[0]["result"].to_string();
    assert!(answer.contains("Cook in Buddy"), "{answer}");
}

const ONE_CUT_OFF: &str = "A recording wasn't finished";

/// The film as the user finds it when Uncut was killed in the middle of a take.
fn after_a_crash(studio: &Studio, sets_up: impl FnOnce(&mut App)) -> App {
    let mut app = studio.open();
    record(&mut app);
    sets_up(&mut app);
    press_start(&mut app);
    until_recorder(&mut app, "Recording");
    app.until("four seconds", |app| seconds(app) > 4.0);
    app.kill();
    let mut app = studio.open();
    ready(&mut app);
    app.until("the offer", |app| app.says("Unfinished take, 0:0"));
    app
}

#[test]
fn takes_that_a_crash_cut_off_are_offered_until_the_user_chose() {
    let bin = tempfile::tempdir().unwrap();
    let studio = studio("allowed").with("UNCUT_BIN", bin.path().to_str().unwrap());
    let mut app = after_a_crash(&studio, |app| {
        choose_window(app);
        pick(app, "Camera", "Drawn camera");
        app.until("the camera", |app| app.says("Camera position"));
    });
    app.picture("record-unfinished");
    assert_eq!(studio.place.saved()["media"], json!([]));
    app.until("the message", |app| app.says(ONE_CUT_OFF));
    app.press("Add");
    app.until("the take", |app| {
        let state = app.state_now();
        state["selected"].as_array().is_some_and(|it| it.len() == 3)
    });
    app.picture("record-unfinished-added");
    assert!(!app.says("Unfinished take"));
    assert!(!app.says(ONE_CUT_OFF));
    let length = app.state()["item"]["duration"].as_f64().unwrap();
    assert!(length >= 60.0, "{length}");
    app.key("cmd+z");
    app.until("undone", |app| app.selected().is_empty());
    drop(app);

    let mut app = after_a_crash(&studio, |app| {
        pick(app, "Camera", "Off");
    });
    assert_eq!(files(&studio), 2);
    let delete = middle(&starting(&mut app, "Delete Voiceover"));
    app.click(delete);
    app.until("it is gone", |app| !app.says("Unfinished take"));
    assert!(!app.says(ONE_CUT_OFF));
    assert_eq!(fs::read_dir(bin.path()).unwrap().count(), 1);
    drop(app);
    let mut app = studio.open();
    ready(&mut app);
    assert!(!app.says("Unfinished take"));
}

/// How blue the left end of the first unfinished take is.
fn blue_of_the_row(app: &mut App) -> i32 {
    let row = app.tree().into_iter().find(|node| {
        let name = node["name"].as_str();
        name.is_some_and(|name| name.starts_with("Unfinished take"))
    });
    let row = row.unwrap();
    let middle = middle(&row);
    let left = middle.0 - row["width"].as_f64().unwrap() / 2.0 + 5.0;
    let width = app.number_in("/window/0");
    let shot = app.pixels();
    let scale = f64::from(shot.width()) / width;
    let pixel = shot.get_pixel((left * scale) as u32, (middle.1 * scale) as u32);
    i32::from(pixel[2]) - i32::from(pixel[0])
}

#[test]
fn several_unfinished_takes_are_pointed_at_and_the_last_goes_from_its_message() {
    let bin = tempfile::tempdir().unwrap();
    let studio = studio("allowed").with("UNCUT_BIN", bin.path().to_str().unwrap());
    let sound_only = |app: &mut App| pick(app, "Camera", "Off");
    drop(after_a_crash(&studio, sound_only));
    let mut app = after_a_crash(&studio, sound_only);
    app.until("the message", |app| {
        app.says("2 recordings weren't finished")
    });
    app.press("Library");
    assert!(!app.says("Unfinished take"));
    app.press("Show");
    app.until("they are lit", |app| blue_of_the_row(app) > 10);
    app.picture_now("record-unfinished-shown");
    app.until("they are not", |app| blue_of_the_row(app) < 5);
    let add = middle(&starting(&mut app, "Add Voiceover"));
    app.click(add);
    app.until("the take", |app| !app.selected().is_empty());
    drop(app);

    let mut app = studio.open_at("960x640");
    ready(&mut app);
    app.until("the message", |app| app.says(ONE_CUT_OFF));
    app.picture("record-unfinished-small");
    app.press("Delete");
    app.until("it is gone", |app| !app.says("Unfinished take"));
    assert!(!app.says(ONE_CUT_OFF));
    assert_eq!(fs::read_dir(bin.path()).unwrap().count(), 1);
}

#[test]
fn the_record_button_stays_in_sight_in_a_small_window() {
    let studio = studio("allowed");
    let mut app = studio.open_at("960x640");
    record(&mut app);
    choose_window(&mut app);
    std::thread::sleep(Duration::from_millis(700));
    app.picture_now("record-panel-small");
    let before = named(&mut app, "Start recording");
    let over = middle(&starting(&mut app, "Screen or window, "));
    app.scroll(over, -2000);
    assert_eq!(named(&mut app, "Start recording"), before);
    app.click(before);
    until_recorder(&mut app, "Recording");
    app.press("Cancel, keep nothing");
}

#[test]
fn a_flow_is_shot_again_from_the_menu_of_its_clip() {
    let studio = studio("allowed");
    fs::create_dir_all(studio.place.film().join("flows")).unwrap();
    let flow = |seconds: u32| {
        let text = format!("# fake-seconds: {seconds}\nsteps: []\n");
        fs::write(studio.place.film().join("flows/login.yaml"), text).unwrap();
    };
    flow(3);
    let mut app = studio.open();
    ready(&mut app);
    add_argent(&mut app);
    record(&mut app);
    choose_phone(&mut app, "iPhone 16");
    app.press("Options");
    to_the_end(&mut app);
    pick(&mut app, "Flow", "login");
    app.press("Options");
    app.press("Record iPhone 16");
    app.until("the take", |app| app.says("is in Media."));
    app.press("Show");
    let add = middle(&starting(&mut app, "Add iPhone 16"));
    app.click(add);
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    let first = studio.place.saved()["media"][0].clone();

    flow(1);
    let clip = app.on_lane("V1", 10.0);
    app.right_click(clip);
    app.picture("record-again-menu");
    app.press("Shoot again");
    app.until("the new take", |app| app.says("shows the new take."));
    app.picture("record-again-done");
    let project = studio.place.saved();
    assert_eq!(project["media"][0]["id"], first["id"]);
    assert_ne!(project["media"][0]["path"], first["path"]);
    let length = clips(&mut app, "V1");
    println!("{length:?}");
    app.key("cmd+z");
    app.until("undone", |_| studio.place.saved()["media"][0] == first);

    at_page(&mut app, "Plugins");
    app.press("Remove Argent");
    app.until("it is gone", |app| app.find("Get Argent").is_some());
    app.key("cmd+w");
    let clip = app.on_lane("V1", 10.0);
    app.right_click(clip);
    app.press("Shoot again");
    app.until("the reason", |app| app.says("Argent has to be added"));
    app.picture("record-again-without-argent");
    app.press("Add");
    app.until("the way", |app| app.find("Get Argent").is_some());
}

#[test]
fn argent_shows_as_one_line_until_it_is_added() {
    let studio = studio("allowed");
    let log = studio.place.path().join("argent.log");
    let studio = studio.with("FAKE_ARGENT_LOG", log.to_str().unwrap());
    let mut app = studio.open();
    record(&mut app);
    app.until("the offer", |app| app.find(OFFER).is_some());
    assert!(!app.says("Simulator or phone, ") && !app.says("npm i"));
    to_the_end(&mut app);
    app.picture("record-no-argent");
    std::thread::sleep(Duration::from_secs(9));
    assert!(!log.exists());
    app.press(OFFER);
    app.until("the plugin", |app| app.find("Get Argent").is_some());
    app.picture("settings-argent");
    app.press("Get Argent");
    app.until("it is on", |app| app.find("Remove Argent").is_some());
    app.key("cmd+w");
    app.until("the row", |app| app.says("Simulator or phone, Off"));
    assert!(app.find(OFFER).is_none());
}

#[test]
fn a_simulator_is_recorded_through_argent() {
    let studio = studio("allowed");
    let log = studio.place.path().join("argent.log");
    let studio = studio.with("FAKE_ARGENT_LOG", log.to_str().unwrap());
    let mut app = studio.open();
    ready(&mut app);
    add_argent(&mut app);
    record(&mut app);
    app.until("the row", |app| app.says("Simulator or phone, Off"));
    to_the_end(&mut app);
    app.picture("record-phone-off");
    let row = middle(&starting(&mut app, "Simulator or phone, "));
    app.click(row);
    app.until("the devices", |app| app.says("iPad Air, off"));
    assert!(app.find("Apple TV").is_none());
    app.picture("record-phone-menu");
    app.press("iPad Air, off");
    app.until("its way", |app| app.find("Turn on iPad Air").is_some());
    app.picture("record-phone-turned-off");
    app.press("Turn on iPad Air");
    app.until("it is on", |app| app.find("Record iPad Air").is_some());

    choose_phone(&mut app, "iPhone 16");
    app.until("the button", |app| app.find("Record iPhone 16").is_some());
    app.picture("record-phone");
    assert!(app.find("Show touches").is_none());
    app.press("Options");
    to_the_end(&mut app);
    app.picture("record-phone-options");
    pick(&mut app, "Longest", "30 seconds");
    app.press("Options");
    app.press("Record iPhone 16");
    app.until("it records", |app| app.find("Stop iPhone 16").is_some());
    app.until("two seconds", |app| app.says_now("0:02."));
    app.picture_now("record-phone-runs");
    app.press("Stop iPhone 16");
    app.until("the take", |app| app.says("is in Media."));
    assert!(app.find("Stop iPhone 16").is_none());
    app.press("Show");
    app.picture("record-phone-media");
    drop(app);

    let mut app = studio.open_at("960x640");
    record(&mut app);
    app.until("the same", |app| app.says("Simulator or phone, iPhone 16"));
    to_the_end(&mut app);
    app.press("Options");
    to_the_end(&mut app);
    app.picture("record-phone-small");
    assert!(app.says("Longest, 30 seconds"));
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
fn the_user_picks_what_an_agent_records() {
    let asked = json!({ "tool": "screen_record", "args": { "source": "Keynote", "seconds": 1 } });
    let studio = Studio::new(&json!([[asked]])).with("UNCUT_DRAWN_CAPTURE", "allowed");
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Record my slides");
    app.until("the card", |app| app.find("Record it").is_some());
    app.press("Record it");
    app.until("the windows", |app| app.says("Simulator, Cook in Buddy"));
    app.picture("record-agent-picker");
    app.press("Simulator, Cook in Buddy");
    until_recorder(&mut app, "Recording");
    app.until("the answer", |_| !studio.results().is_empty());
    let answer = studio.results()[0]["result"].to_string();
    assert!(answer.contains("Cook in Buddy"), "{answer}");
}

#[test]
fn an_agent_starts_the_simulator_that_the_user_allows() {
    let asked = json!({ "device": "iPad Air", "bundleId": "com.example.cook" });
    let boot = || json!({ "tool": "argent_boot", "args": asked });
    let list = json!({ "tool": "argent_boot", "args": {} });
    let studio = Studio::new(&json!([[list, boot(), boot(), boot()]]));
    let log = studio.place.path().join("argent.log");
    let studio = studio
        .with("ARGENT_BIN", &crate::studio::helper("fake-argent/argent"))
        .with("FAKE_ARGENT_LOG", log.to_str().unwrap());
    let mut app = studio.open();
    ready(&mut app);
    add_argent(&mut app);
    say(&mut app, "Record the app on an iPad");
    app.until("the card", |app| app.says("Start iPad Air?"));
    app.press("Don't");
    app.until("another card", |app| {
        studio.results().len() == 2 && app.says("Start iPad Air?")
    });
    app.picture("record-agent-boots");
    app.press("Start it");
    app.until("the answers", |_| studio.results().len() == 4);
    let answers = studio.results();
    let said = |at: usize| answers[at]["result"].to_string();
    assert!(said(0).contains("SIM-IPAD-OFF"), "{answers:?}");
    assert!(
        said(1).contains("didn't want iPad Air started"),
        "{answers:?}"
    );
    assert!(said(2).contains("SIM-IPAD-OFF") && !said(2).contains("already"));
    assert!(said(3).contains("already"), "{answers:?}");
}

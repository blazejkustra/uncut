//! The offline voiceover in the window: a recording becomes a voice, which reads a script.

use std::time::{Duration, Instant};

use serde_json::json;
use uncut_voice::serve_tiny_model;

use crate::app::{App, At, middle};
use crate::studio::{Studio, into_sight, named, ready, timeline_top};

const LIBRARY: At = At(150.0, 280.0);
/// The model of a debug build works slowly.
const PATIENCE: Duration = Duration::from_secs(90);

fn open(studio: &Studio) -> App {
    let mut app = studio.open();
    ready(&mut app);
    if app.find("Generate").is_none() {
        app.press("Library");
    }
    app.press("Generate");
    app.until("what can be made", |app| app.says("Made with"));
    let sound = app.find_role("AXRadioButton", "Sound");
    app.click(middle(&sound));
    let offline = named(&mut app, "Voiceover (offline)");
    app.click(offline);
    app
}

fn reach(app: &mut App, name: &str) {
    let edge = timeline_top(app) - 24.0;
    into_sight(app, name, LIBRARY, edge);
}

fn press(app: &mut App, name: &str) {
    reach(app, name);
    app.press(name);
}

fn until_made(app: &mut App, what: &str, is_made: impl Fn(&mut App) -> bool) {
    let begun = Instant::now();
    while !is_made(app) {
        if begun.elapsed() > PATIENCE {
            app.picture_now("voice-stuck");
            panic!("never {what}");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn the_user_reads_a_text_and_their_voice_reads_the_script() {
    let model = serve_tiny_model(Duration::from_millis(40)).unwrap();
    let studio = Studio::new(&json!([])).with("UNCUT_REVERB_MODEL_URL", &model);
    let mut app = open(&studio);
    app.picture("voice-offline");
    press(&mut app, "Clone a voice");
    app.picture("voice-form");
    press(&mut app, "Record, your voice");
    app.until("the recording", |app| {
        app.find("Stop, the text is read").is_some()
    });
    std::thread::sleep(Duration::from_millis(3600));
    app.picture_now("voice-reading");
    press(&mut app, "Stop, the text is read");
    app.until("the take", |app| app.find("Play the recording").is_some());
    press(&mut app, "Clone the voice");
    assert!(app.find("Cancel").is_none(), "cloned without a yes");
    press(&mut app, "This is my own voice and I agree to clone it");
    app.picture("voice-ready");
    press(&mut app, "Clone the voice");
    app.until("the download", |app| {
        app.says("Downloading the voice model")
    });
    app.picture_now("voice-cloning");
    until_made(&mut app, "the voice", |app| {
        app.tree_now()
            .iter()
            .any(|node| node["name"] == "Remove My voice")
    });
    app.picture("voice-cloned");

    let script = app.find_role("AXTextArea", "Script");
    app.click(middle(&script));
    app.write("Hello there.");
    app.key("cmd+return");
    until_made(&mut app, "the voiceover", |app| {
        app.says_now("is on the timeline and in Media.")
    });
    app.picture("voice-over");

    press(&mut app, "Remove My voice");
    app.picture("voice-remove");
    press(&mut app, "Remove");
    app.until("no voice of the user", |app| {
        app.find("Remove My voice").is_none() && !app.says("My voice (yours)")
    });
}

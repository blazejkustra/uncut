//! The Mixer in the place of the lanes.

use serde_json::{Value, json};

use crate::app::{App, At, middle};

fn mixer() -> App {
    let mut app = App::film();
    app.press("Mixer");
    app
}

fn track(app: &mut App, id: &str) -> Value {
    app.state()["mixer"]["tracks"][id].clone()
}

fn revision(app: &mut App) -> f64 {
    app.number_in("/project/revision")
}

fn effects(app: &mut App, id: &str) -> Vec<String> {
    let effects = track(app, id)["effects"].as_array().cloned();
    let effects = effects.unwrap_or_default();
    let modules = effects.iter().map(|it| it["module"].as_str().unwrap());
    modules.map(str::to_string).collect()
}

#[test]
fn it_takes_the_place_of_the_lanes_and_gives_it_back() {
    let mut app = App::film();
    assert_eq!(app.state()["mixer"], Value::Null);
    app.press("Mixer");
    assert!(app.find("Volume of Voice").is_some());
    assert!(app.find("Volume of Titles").is_none(), "titles are silent");
    assert!(app.find("Split at the playhead").is_none());
    app.picture("mixer");
    app.press("Mixer");
    assert_eq!(app.state()["mixer"], Value::Null);
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    assert_eq!(app.selected(), ["shot-2", "voice-2"]);
}

#[test]
fn a_fader_is_one_edit_and_a_double_click_brings_it_back() {
    let mut app = mixer();
    let before = revision(&mut app);
    let fader = middle(&app.find_role("AXSlider", "Volume of Music"));
    let zero = At(fader.0, fader.1 - 41.0);
    app.pull(zero, At(zero.0, zero.1 + 40.0), "");
    let shown = app.find_role("AXSlider", "Volume of Music");
    assert_ne!(shown["value"], "0.0 dB");
    assert_eq!(revision(&mut app), before, "a draft is no edit");
    app.pointer("up", At(zero.0, zero.1 + 40.0), 1, "");
    let gain = track(&mut app, "music")["gainDb"].as_f64().unwrap();
    assert!((-20.0..-6.0).contains(&gain), "{gain}");
    assert_eq!(revision(&mut app), before + 1.0);
    app.double_click(fader);
    assert!(track(&mut app, "music")["gainDb"].is_null());
    app.key("cmd+z");
    app.key("cmd+z");
    assert_eq!(app.state()["project"]["canUndo"], false);
}

#[test]
fn a_fader_works_from_the_keyboard() {
    let mut app = mixer();
    app.focus("AXSlider", "Master volume");
    app.key("down");
    app.key("shift+down");
    let gain = app.state()["mixer"]["master"]["gainDb"].as_f64().unwrap();
    assert_eq!(gain, -3.5);
}

#[test]
fn mute_solo_and_pan_say_what_is_left_to_hear() {
    let mut app = mixer();
    app.press("Solo Voice");
    assert_eq!(track(&mut app, "voice")["solo"], true);
    let note = app.tree().into_iter().find(|it| {
        let name = it["name"].as_str().unwrap_or_default();
        name.contains("Voice") && name.contains("solo")
    });
    assert!(note.is_some(), "the note over the strips");
    app.press("End solo of Voice");
    app.press("Mute Music");
    assert_eq!(track(&mut app, "music")["mute"], true);
    app.press("Unmute Music");
    assert_eq!(track(&mut app, "music")["mute"], false);

    let pan = middle(&app.find_role("AXSlider", "Pan of Voice"));
    app.drag(pan, At(pan.0 - 20.0, pan.1), "");
    let panned = track(&mut app, "voice")["pan"].as_f64().unwrap();
    assert!((-0.8..-0.2).contains(&panned), "{panned}");
    app.double_click(At(pan.0 - 20.0, pan.1));
    assert!(track(&mut app, "voice")["pan"].is_null());
}

#[test]
fn a_knob_of_the_eq_moves_its_band() {
    let mut app = mixer();
    app.press("Add an effect to Voice");
    app.press("Voice preset, EQ and compressor");
    assert_eq!(effects(&mut app, "voice"), ["audio.eq", "audio.compressor"]);
    app.press("EQ on Voice");
    app.picture("mixer-eq");
    let graph = app.find("Curve of the EQ").unwrap();
    let part = |name: &str| graph[name].as_f64().unwrap();
    let across = |hz: f64| part("x") + part("width") * (hz / 20.0).log10() / 3.0;
    let up = |db: f64| part("y") + part("height") / 2.0 - (part("height") / 2.0 - 6.0) * db / 18.0;
    let before = revision(&mut app);
    app.drag(
        At(across(3500.0), up(4.0)),
        At(across(1000.0), up(-9.0)),
        "",
    );
    let eq = track(&mut app, "voice")["effects"][0]["params"].clone();
    assert!(
        (eq["midHz"].as_f64().unwrap() - 1000.0).abs() < 40.0,
        "{eq}"
    );
    assert_eq!(eq["midGainDb"], -9.0);
    assert_eq!(eq["lowCutHz"], 80.0);
    assert_eq!(revision(&mut app), before + 1.0);
}

#[test]
fn an_effect_is_switched_moved_and_removed() {
    let mut app = mixer();
    app.press("Add an effect to Voice");
    app.press("Voice preset, EQ and compressor");
    app.press("Compressor on Voice");
    app.picture("mixer-compressor");
    let switch = middle(&app.find_role("AXCheckBox", "Compressor on Voice"));
    app.click(switch);
    assert_eq!(track(&mut app, "voice")["effects"][1]["bypass"], true);
    app.press("Earlier");
    assert_eq!(effects(&mut app, "voice"), ["audio.compressor", "audio.eq"]);
    app.press("Remove");
    assert_eq!(effects(&mut app, "voice"), ["audio.eq"]);
    assert!(app.find("Curve of the compressor").is_none());
}

#[test]
fn music_goes_down_under_the_voice() {
    let mut app = mixer();
    app.press("Add an effect to Music");
    app.press("Ducking");
    let duck = track(&mut app, "music")["effects"][0].clone();
    assert_eq!(duck["module"], "audio.duck");
    assert_eq!(duck["params"]["under"], json!(["voice"]));
    app.press("Ducking under Voice, on Music");
    app.picture("mixer-ducking");
    app.press("Under Voice");
    let duck = track(&mut app, "music")["effects"][0].clone();
    assert_eq!(duck["params"]["under"], json!([]));
}

#[test]
fn the_master_has_a_ceiling_and_a_target() {
    let mut app = mixer();
    let limiter = app.tree().into_iter().find(|it| {
        let name = it["name"].as_str().unwrap_or_default();
        name.starts_with("Limiter, ")
    });
    app.click(middle(&limiter.unwrap()));
    app.picture("mixer-limiter");
    let switch = middle(&app.find_role("AXCheckBox", "Limiter"));
    app.click(switch);
    assert!(app.find("Limiter, off").is_some());
    app.key("escape");
    app.press("Loudness target, Normal, \u{2212}14 LUFS");
    app.press("Broadcast, \u{2212}23 LUFS");
    let master = app.state()["mixer"]["master"].clone();
    assert_eq!(master["loudness"]["targetLufs"], -23.0, "{master}");
}

#[test]
fn the_meters_move_while_it_plays_and_rest_after() {
    let mut app = mixer();
    app.key("space");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let state = app.tell(json!({ "do": "state" }));
    let level = |of: &str| state["mixer"]["levels"][of][0].as_f64().unwrap();
    assert!(level("music") > -30.0 && level("master") > -30.0, "{state}");
    app.picture("mixer-plays");
    app.key("space");
    std::thread::sleep(std::time::Duration::from_millis(2500));
    assert_eq!(app.state()["mixer"]["levels"], json!({}));
    let rest = app.tell(json!({ "do": "rest", "seconds": 3.0 }));
    assert_eq!(rest["before"], rest["after"], "{rest}");
    assert_eq!(rest["seconds_with_a_wanted_frame"], 0, "{rest}");
}

#[test]
fn it_fits_a_small_window_and_an_empty_project() {
    let mut app = mixer();
    app.resize(960, 600);
    app.picture("mixer-960x600");
    let solo = app.place("Solo Music");
    assert!(solo.0 < 720.0 && solo.1 < 600.0, "{solo:?}");

    drop(app);
    let mut app = App::start(&["--sample", "empty"]);
    for track in ["A1, Voice", "A1, Music"] {
        let head = app.place(track);
        app.right_click(head);
        app.press("Delete track");
    }
    app.press("Mixer");
    let words =
        "Nothing makes sound yet. Add a clip with sound or music, and its track shows up here.";
    assert!(app.find(words).is_some());
    app.picture("mixer-empty");
}

#[test]
fn a_panel_leaves_its_strip_in_sight() {
    let mut app = mixer();
    app.press("Add an effect to Voice");
    app.press("Voice preset, EQ and compressor");
    let strip = app.find_role("AXGroup", "Voice");
    let edge = strip["x"].as_f64().unwrap() + strip["width"].as_f64().unwrap();
    app.press("EQ on Voice");
    let panel = app.find("Curve of the EQ").unwrap();
    assert!(panel["x"].as_f64().unwrap() > edge);
}

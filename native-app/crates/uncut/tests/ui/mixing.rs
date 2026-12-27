//! What the mix adds up to: effects with what they wait for, ducking, beats, and the loudness the
//! preview plays at.

use serde_json::Value;

use crate::app::{App, At, middle};
use crate::studio::rests;

fn mixer() -> App {
    let mut app = App::film();
    app.press("Mixer");
    app
}

fn loudness(app: &mut App) -> Value {
    app.state_now()["loudness"].clone()
}

fn choose(app: &mut App, select: &str, choice: &str) {
    let nodes = app.tree().into_iter();
    let mut nodes = nodes.filter(|node| {
        let name = node["name"].as_str();
        name.is_some_and(|name| name.starts_with(select))
    });
    let at = middle(&nodes.next().unwrap_or_else(|| panic!("no {select}")));
    app.click(at);
    app.press(choice);
}

#[test]
fn the_preview_plays_at_the_target_or_as_mixed() {
    let mut app = mixer();
    app.until("measured", |app| loudness(app)["measuring"] == false);
    app.picture("mixer-target");
    let measured = loudness(&mut app);
    assert_eq!(measured["says"], "−20 LUFS, +6.0 dB");
    assert_eq!(measured["gain"], 6.0);
    choose(&mut app, "How loud the preview plays", "As mixed");
    assert_eq!(loudness(&mut app)["gain"], 0.0);
    assert_eq!(loudness(&mut app)["says"], "Not at the target");
    choose(&mut app, "How loud the preview plays", "At target");
    app.until("measured again", |app| loudness(app)["measuring"] == false);
    assert_eq!(loudness(&mut app)["gain"], 6.0);
}

#[test]
fn a_target_of_your_own_is_typed() {
    let mut app = mixer();
    let field = app.tree().into_iter().find(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        name == "Target loudness"
    });
    app.double_click(middle(&field.expect("the target's number")));
    app.key("cmd+a");
    app.write("-18");
    app.key("return");
    app.wait();
    let target = app.state()["mixer"]["master"]["loudness"]["targetLufs"].as_f64();
    assert_eq!(target, Some(-18.0));
    app.key("cmd+z");
    assert!(app.state()["mixer"]["master"]["loudness"].is_null());
}

#[test]
fn an_effect_says_what_it_waits_for() {
    let mut app = mixer();
    app.press("Add an effect to Music");
    app.press("Denoise");
    app.press("Denoise on Music");
    app.wait();
    app.picture("mixer-denoise");
}

#[test]
fn a_number_dragged_in_an_effect_is_one_edit() {
    let mut app = mixer();
    app.press("Add an effect to Voice");
    app.press("Compressor");
    app.press("Compressor on Voice");
    app.picture("mixer-compressor");
    let before = app.number_in("/project/revision");
    let slider = app.tree().into_iter().find(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        node["role"] == "AXSlider" && name == "Compressor, threshold"
    });
    let at = middle(&slider.expect("the threshold"));
    app.drag(at, At(at.0 + 25.0, at.1), "");
    assert_eq!(app.number_in("/project/revision"), before + 1.0);
    app.key("escape");
    app.key("cmd+z");
    let effects = app.state()["mixer"]["tracks"]["voice"]["effects"].clone();
    assert!(effects[0]["params"]["thresholdDb"].is_null(), "{effects}");
}

#[test]
fn meters_fall_and_then_the_mixer_rests() {
    let mut app = mixer();
    app.key("space");
    app.until("on its way", |app| app.number("frame") > 20.0);
    app.key("space");
    app.until("still", |app| app.state()["playing"] == false);
    std::thread::sleep(std::time::Duration::from_secs(4));
    rests(&mut app);
}

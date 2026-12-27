//! The settings of the effects and shaders of a clip, each seen in the picture and undone.

use std::path::Path;

use serde_json::{Value, json};

use crate::app::App;
use crate::controls::{GONE, STILL, Table, choose, write_tracks};
use crate::effects::show_group;
use crate::inspector::{at, flip, press, slider, typed};
use crate::properties::{open_at, seek, select};
use crate::real::Place;

fn effects_of(place: &Place) -> Vec<Value> {
    let saved = place.saved();
    let tracks = saved["tracks"].as_array().unwrap().iter();
    let items = tracks.flat_map(|track| track["items"].as_array().unwrap().clone());
    let effects = items.filter_map(|item| item["effects"].as_array().cloned());
    effects.flatten().collect()
}

fn add(app: &mut App, name: &str) {
    press(app, "Add an effect");
    app.press(name);
}

fn remove(app: &mut App, name: &str) {
    press(app, &format!("Remove {}", name.to_lowercase()));
}

#[test]
fn every_setting_of_an_effect_is_seen_and_undone() {
    let place = Place::new();
    let mut app = place.with_footage(STILL);
    open_at(&mut app, "V1");
    seek(&mut app, "00:00:01:10");
    let mut table = Table::new(app);
    let settings: [(&str, &[(&str, &str)]); 11] = [
        ("Blur", &[("amount", "40")]),
        ("Sharpen", &[("amount", "2")]),
        ("Vignette", &[("amount", "100"), ("size", "5")]),
        ("Film grain", &[("amount", "100")]),
        (
            "Glow",
            &[("amount", "100"), ("threshold", "10"), ("radius", "60")],
        ),
        ("RGB split", &[("amount", "40")]),
        ("Pixelate", &[("size", "70")]),
        ("Posterize", &[("levels", "2")]),
        ("Letterbox", &[("ratio", "3")]),
        ("Shake", &[("amount", "80"), ("speed", "7")]),
        ("Zoom pulse", &[("amount", "40"), ("every", "3")]),
    ];
    for (name, numbers) in settings {
        let before = table.keep(name, |app| add(app, name));
        for (number, words) in numbers {
            table.see_number(&format!("{name}, {number}"), words);
        }
        flip(&mut table.app, name);
        table.until(&format!("{name}, off"), &before, |share| share < GONE);
        table.quiet(|app| remove(app, name));
    }
    table.keep("Chroma key", |app| add(app, "Chroma key"));
    table.see_colour("Key colour");
    table.see_number("Chroma key, tolerance", "90");
    table.see_number("Chroma key, softness", "90");
    table.see_number("Chroma key, spill removal", "0");
    table.sheet("effect-settings");
}

#[test]
fn a_blend_mode_mixes_a_clip_with_what_is_under_it() {
    let place = Place::new();
    assert!(place.with_footage(STILL).quit());
    let media = place.saved()["media"][0]["id"].clone();
    let over = json!([{
        "id": "over", "type": "clip", "media": media, "start": 0, "duration": 90,
        "transform": { "x": 300, "scale": 0.8 },
    }]);
    write_tracks(&place, |tracks| {
        let track = json!({ "id": "over-track", "kind": "video", "name": "Over", "items": over });
        tracks.insert(0, track);
    });
    let mut app = place.open();
    let lanes = app.state()["lanes"].as_array().unwrap().clone();
    let holds = |lane: &&Value| lane["clips"].to_string().contains("\"over\"");
    let number = lanes.iter().find(holds).unwrap()["number"].clone();
    open_at(&mut app, number.as_str().unwrap());
    let mut table = Table::new(app);
    table.keep("Blend mode", |app| add(app, "Blend mode"));
    for mode in ["Normal", "Multiply", "Overlay", "Add", "Lighten", "Darken"] {
        table.see_choice("Mode", mode);
    }
    table.sheet("blend");
}

#[test]
fn a_shader_has_settings_of_its_own() {
    let place = Place::new();
    let mut app = place.with_footage(STILL);
    open_at(&mut app, "V1");
    app.press("Effects");
    show_group(&mut app, "All effects", "Shaders");
    let mut table = Table::new(app);
    let plain = table.keep("Halftone", |app| app.press("Halftone"));
    let before = table.keep("Dot size (px)", |app| typed(app, "Dot size (px)", "40"));
    press(&mut table.app, "Reset dot size (px)");
    table.until("the dots, reset", &before, |share| share < GONE);
    table.see("Dot size, dragged", |app| {
        let size = slider(app, "Dot size (px)");
        app.drag(at(&size, 0.15), at(&size, 0.9), "");
    });
    table.see_number("Angle", "10");
    for colour in ["Ink", "Paper"] {
        table.see_colour(colour);
    }
    table.keep("Colour dots", |app| flip(app, "Colour dots"));
    table.app.picture("shader-settings");
    press(&mut table.app, "Reset colour dots");
    table.until("one ink, reset", &before, |share| share < GONE);
    table.quiet(|app| flip(app, "Halftone"));
    table.until("the shader, off", &plain, |share| share < GONE);
    table.quiet(|app| flip(app, "Halftone"));
    table.until("the shader, on", &before, |share| share < GONE);
    table.quiet(|app| remove(app, "Halftone"));
    table.until("the shader, removed", &plain, |share| share < GONE);
    let saved = place.saved().to_string();
    assert!(!saved.contains("effect.shader"), "{saved}");
    table.sheet("shader");
}

fn titles(place: &Place) {
    write_tracks(place, |tracks| {
        for (id, words, y) in [("low", "Second line", 300), ("high", "First line", 120)] {
            let items = json!([{
                "id": id, "type": "text", "text": words, "start": 0, "duration": 90,
                "style": { "preset": "text.big-title" }, "transform": { "x": 200, "y": y },
            }]);
            let track =
                json!({ "id": format!("t-{id}"), "kind": "text", "name": id, "items": items });
            tracks.insert(0, track);
        }
    });
}

fn select_titles(app: &mut App) {
    open_at(app, "V4");
    let other = app.on_lane("V3", 30.0);
    app.click_with(other, "cmd");
    assert!(app.says("2 texts"));
}

fn cutouts(place: &Place) -> usize {
    let effects = effects_of(place);
    effects
        .iter()
        .filter(|it| it["module"] == "effect.cutout")
        .count()
}

#[test]
fn a_text_stays_in_front_when_nobody_is_in_the_clip() {
    let place = Place::new();
    assert!(place.with_footage(STILL).quit());
    titles(&place);
    let mut app = place.open();
    select_titles(&mut app);
    app.picture("texts-together");
    let before = app.number_in("/project/revision");
    press(&mut app, "Put behind the person");
    app.until("an answer", |app| {
        app.says_now("Nobody is in the picture under that text")
    });
    app.picture("texts-nobody");
    assert_eq!(cutouts(&place), 0);
    assert_eq!(app.number_in("/project/revision"), before);
}

/// Footage of the still picture that UNCUT_PERSON names, which shows a person's face.
fn person() -> String {
    let picture = std::env::var("UNCUT_PERSON").unwrap();
    assert!(Path::new(&picture).is_file());
    format!("movie='{picture}',scale=640:480,loop=-1:1:0,setpts=N/30/TB,trim=duration=4")
}

fn looked(app: &mut App) {
    let works = ["Looking at", "Removing the", "Finding faces"];
    app.until("a look at the footage", |app| {
        !works.iter().any(|work| app.says_now(work))
    });
}

#[test]
#[ignore = "needs a picture of a person"]
fn several_texts_go_behind_the_person_with_one_edit() {
    let place = Place::new();
    assert!(place.with_footage(&person()).quit());
    titles(&place);
    let mut app = place.open();
    select_titles(&mut app);
    app.picture("texts-together");
    let before = app.number_in("/project/revision");
    press(&mut app, "Put behind the person");
    app.until("the clip over the texts", |_| cutouts(&place) == 1);
    assert_eq!(app.number_in("/project/revision"), before + 1.0);
    looked(&mut app);
    app.picture("texts-behind");
    app.key("cmd+z");
    app.until("undone", |_| cutouts(&place) == 0);
}

#[test]
#[ignore = "needs a picture of a person"]
fn a_person_is_cut_out_and_their_face_blurred() {
    let place = Place::new();
    let mut app = place.with_footage(&person());
    open_at(&mut app, "V1");
    seek(&mut app, "1");
    let mut table = Table::new(app);
    let plain = table.keep("Remove background", |app| {
        add(app, "Remove background");
        looked(app);
    });
    table.see_number("Remove background, edge softness", "5");
    table.see_number("Remove background, shrink edge", "100");
    table.keep("Keep, Subject", |app| {
        choose(app, "Keep", "Subject");
        looked(app);
    });
    table.quiet(|app| remove(app, "Remove background"));
    table.until("the background again", &plain, |share| share < GONE);
    table.keep("Face blur", |app| {
        add(app, "Face blur");
        looked(app);
    });
    table.see_choice("Shape", "Rectangle");
    table.see_number("Face blur, amount", "80");
    table.see_number("Face blur, feather", "100");
    table.quiet(|app| remove(app, "Face blur"));
    table.sheet("person");
}

#[test]
#[ignore = "needs a picture of a person"]
fn several_texts_are_seen_behind_the_person() {
    let place = Place::new();
    assert!(place.with_footage(&person()).quit());
    titles(&place);
    let mut app = place.open();
    select_titles(&mut app);
    let mut table = Table::new(app);
    table.app.picture("texts-before-the-person");
    table.keep("behind", |app| {
        press(app, "Put behind the person");
        app.until("the clip over the texts", |_| cutouts(&place) == 1);
        select(app, "V5");
        looked(app);
    });
    table.app.picture("texts-behind-the-person");
}

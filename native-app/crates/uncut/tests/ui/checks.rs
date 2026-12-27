//! What the checks of a project find, in the Inspector.

use std::fs;

use serde_json::json;

use crate::app::App;
use crate::real::Place;

fn first_text(place: &Place) -> f64 {
    let saved = place.saved();
    let tracks = saved["tracks"].as_array().unwrap();
    let texts = tracks.iter().find(|track| track["kind"] == "text").unwrap();
    texts["items"][0]["duration"].as_f64().unwrap()
}

fn finding(app: &mut App, says: &str) -> Option<crate::app::At> {
    let tree = app.tree();
    let is_it = |node: &&serde_json::Value| {
        node["role"] == "AXButton" && node["name"].as_str().is_some_and(|it| it.contains(says))
    };
    tree.iter().find(is_it).map(crate::app::middle)
}

#[test]
fn a_finding_goes_to_its_place_and_its_fix_makes_it_go_away() {
    let place = Place::new();
    assert!(place.with_clip(9).quit());
    let mut saved = place.saved();
    let tracks = saved["tracks"].as_array_mut().unwrap();
    let texts = tracks.iter_mut().find(|track| track["kind"] == "text");
    texts.expect("a track for texts")["items"] = json!([
        { "id": "quick", "type": "text", "start": 30, "duration": 30,
          "text": "Nobody reads this many words in a second",
          "style": { "preset": "text.title" } },
        { "id": "gone", "type": "text", "start": 150, "duration": 110,
          "text": "Another face", "style": { "preset": "text.title", "font": "Papyrus Gone" } },
    ]);
    fs::write(place.film().join("project.json"), saved.to_string()).unwrap();

    let mut app = place.open();
    app.press("Inspector");
    app.press("Checks");
    app.until("checked", |app| finding(app, "Papyrus Gone").is_some());
    app.picture("checks-found");
    let slow = finding(&mut app, "0:01, ").expect("the text that is gone too soon");
    app.click(slow);
    app.until("at the text", |app| app.number("frame") == 30.0);
    app.picture("checks-jumped");

    assert_eq!(first_text(&place), 30.0);
    app.press("Fix");
    app.until("longer", |_| first_text(&place) > 60.0);
    app.until("checked again", |app| finding(app, "0:01, ").is_none());
    app.picture("checks-fixed");
}

#[test]
fn a_missing_font_of_the_theme_and_of_captions_goes_to_its_words() {
    let place = Place::new();
    assert!(place.with_clip(9).quit());
    let mut saved = place.saved();
    saved["theme"]["fonts"]["display"] = "Theme Gone".into();
    let media = saved["media"][0]["id"].clone();
    let tracks = saved["tracks"].as_array_mut().unwrap();
    let texts = tracks.iter_mut().find(|track| track["kind"] == "text");
    texts.expect("a track for texts")["items"] = json!([
        { "id": "plain", "type": "text", "start": 0, "duration": 80,
          "text": "Fine as it is", "style": { "preset": "text.title" } },
        { "id": "themed", "type": "text", "start": 90, "duration": 80,
          "text": "In the theme", "style": { "preset": "text.title", "font": "display" } },
        { "id": "said", "type": "captions", "source": media, "start": 200, "duration": 60,
          "words": [{ "text": "hello", "start": 0, "end": 1 }],
          "style": { "preset": "text.captions", "font": "Captions Gone" } },
    ]);
    fs::write(place.film().join("project.json"), saved.to_string()).unwrap();

    let mut app = place.open();
    app.press("Inspector");
    app.press("Checks");
    app.until("checked", |app| finding(app, "Theme Gone").is_some());
    app.picture("checks-fonts");
    let places = [
        ("Theme Gone", 90.0, "themed"),
        ("Captions Gone", 200.0, "said"),
    ];
    for (font, frame, words) in places {
        let found = finding(&mut app, font).expect("the font that isn't there");
        app.click(found);
        app.until("at its words", |app| app.number("frame") == frame);
        assert_eq!(app.selected(), [words]);
    }
}

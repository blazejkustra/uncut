//! Captions: making them, their eight styles, their cards, and the file they can become.

use std::collections::HashSet;
use std::fs;

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::inspector::{flip, typed, typed_length};
use crate::properties::seek;
use crate::real::clips;
use crate::settings::at_page;
use crate::studio::named;
use crate::talk::{SAID, Talk, answer, revision, text};

const STYLES: [&str; 8] = [
    "Box",
    "Outline",
    "Karaoke",
    "Highlight",
    "Word box",
    "Big yellow",
    "Minimal",
    "Card",
];

fn made(talk: &Talk) -> App {
    let mut app = talk.read();
    make(&mut app);
    app
}

pub fn make(app: &mut App) {
    app.press("Make captions");
    app.picture("captions-make");
    app.press("Make");
    app.until("captions", |app| captions(app).is_some());
}

fn captions(app: &mut App) -> Option<Value> {
    let state = app.state();
    let lanes = state["lanes"].as_array()?.iter();
    let mut clips = lanes.flat_map(|lane| lane["clips"].as_array().cloned().unwrap_or_default());
    clips.find(|clip| clip["kind"] == "captions")
}

pub fn item(app: &mut App) -> Value {
    app.state()["item"].clone()
}

pub fn on_captions(app: &mut App, frame: f64) -> At {
    let state = app.state();
    let lanes = state["lanes"].as_array().unwrap();
    let has = |lane: &&Value| {
        let clips = lane["clips"].as_array();
        clips.is_some_and(|clips| clips.iter().any(|clip| clip["kind"] == "captions"))
    };
    let number = lanes.iter().find(has).unwrap()["number"].as_str().unwrap();
    app.on_lane(number, frame)
}

pub fn select(app: &mut App) {
    let at = on_captions(app, 40.0);
    app.click(at);
    if app.state()["panels"]["inspector"] == 0.0 {
        app.press("Inspector");
    }
    assert_eq!(item(app)["type"], "captions");
}

/// The words of a card stand open once it's chosen in the inspector.
pub fn open_card(app: &mut App, words: &str) {
    let mut nodes = app.tree().into_iter();
    let after_its_time = format!(", {words}");
    let card = nodes.find(|node| {
        let name = node["name"].as_str();
        name.is_some_and(|name| name.contains(&after_its_time))
    });
    app.click(middle(&card.expect("a card")));
    app.wait();
}

#[test]
fn captions_are_made_of_the_words_and_undone_as_one() {
    let talk = Talk::new();
    let mut app = made(&talk);
    app.picture("captions-made");
    select(&mut app);
    let words = item(&mut app)["words"].as_array().unwrap().len();
    assert_eq!(words, 12);
    open_card(&mut app, "So um");
    app.picture("captions-inspector");
    app.key("cmd+z");
    app.until("gone", |app| captions(app).is_none());
    assert_eq!(clips(&mut app, "V1").len(), 1);
}

#[test]
fn each_of_the_eight_styles_shows_and_is_one_edit() {
    let talk = Talk::new();
    let mut app = made(&talk);
    select(&mut app);
    open_card(&mut app, "So um");
    app.until("the tiles", |app| {
        STYLES.iter().all(|name| app.find(name).is_some())
    });
    let mut looks = HashSet::new();
    for name in STYLES {
        let before = revision(&mut app);
        app.press(name);
        app.wait();
        let style = item(&mut app)["style"].to_string();
        looks.insert(style);
        assert!(revision(&mut app) <= before + 1.0, "{name} is one edit");
        app.picture(&format!(
            "captions-style-{}",
            name.to_lowercase().replace(' ', "-")
        ));
    }
    assert_eq!(looks.len(), STYLES.len());
}

#[test]
fn new_captions_get_the_style_chosen_in_the_settings() {
    let talk = Talk::new();
    let mut app = talk.read();
    at_page(&mut app, "Editing");
    app.press("Default style, As chosen when making them");
    app.press("Karaoke");
    app.key("escape");
    make(&mut app);
    select(&mut app);
    let made = item(&mut app)["style"].clone();
    app.press("Karaoke");
    app.wait();
    assert_eq!(item(&mut app)["style"], made);
}

fn captions_spans(app: &mut App) -> Vec<(f64, f64)> {
    let state = app.state();
    let lanes = state["lanes"].as_array().unwrap().iter();
    let clips = lanes.flat_map(|lane| lane["clips"].as_array().cloned().unwrap_or_default());
    let captions = clips.filter(|clip| clip["kind"] == "captions");
    let of = |clip: &Value, field: &str| clip[field].as_f64().unwrap();
    captions
        .map(|clip| (of(&clip, "start"), of(&clip, "duration")))
        .collect()
}

fn captions_ends(app: &mut App) -> Vec<f64> {
    let spans = captions_spans(app).into_iter();
    spans.map(|(start, duration)| start + duration).collect()
}

#[test]
fn chosen_captions_alone_are_split_and_shortened() {
    let talk = Talk::new();
    let mut app = made(&talk);
    select(&mut app);
    assert_eq!(item(&mut app)["coversMain"], true);
    seek(&mut app, "3");
    app.key("cmd+b");
    app.until("two halves", |app| captions_ends(app).len() == 2);
    app.picture("captions-split");
    typed_length(&mut app, "2");
    app.until("shorter", |app| captions_ends(app) == [90.0, 150.0]);
    seek(&mut app, "6");
    app.picture("captions-shortened");
    app.key("cmd+b");
    app.until("why not", |app| {
        app.says("Move the playhead over the selected item to split it.")
    });
    app.key("cmd+c");
    app.until("why not", |app| {
        app.says("Captions follow the speech, so they can't be copied.")
    });
    assert_eq!(clips(&mut app, "V1").len(), 1);
    app.key("cmd+z");
    app.key("cmd+z");
    app.until("whole", |app| captions_ends(app) == [240.0]);
}

fn film_end(app: &mut App) -> f64 {
    let last = clips(app, "V1").pop().unwrap();
    last["start"].as_f64().unwrap() + last["duration"].as_f64().unwrap()
}

#[test]
fn split_captions_stay_with_their_words_when_a_clip_goes_and_when_remade() {
    let talk = Talk::new();
    let mut said = SAID.map(|(text, from, to)| (text.to_string(), from, to));
    said[0].0 = "Um,".to_string();
    said[1].0 = "ducking".to_string();
    fs::write(talk.tool("answer.json"), answer(&said).to_string()).unwrap();
    let mut app = talk.read();
    app.press("Remove fillers");
    app.until("a capital", |app| {
        text(app).starts_with("Ducking welcome to")
    });
    make(&mut app);
    let end = captions_ends(&mut app)[0];
    seek(&mut app, "3");
    let first = app.on_lane("V1", 40.0);
    app.click(first);
    app.key("cmd+b");
    app.until("two clips", |app| clips(app, "V1").len() >= 2);
    select(&mut app);
    seek(&mut app, "5");
    app.key("cmd+b");
    app.until("two halves", |app| captions_ends(app) == [150.0, end]);
    app.picture("captions-pieces");
    app.click(first);
    app.key("shift+delete");
    app.until("without the clip", |app| film_end(app) < end);
    let gone = end - film_end(&mut app);
    assert!(gone > 80.0, "{gone} frames went");
    assert_eq!(captions_ends(&mut app), [150.0 - gone, end - gone]);
    app.picture("captions-pieces-moved");
    let pieces = captions_spans(&mut app);
    app.press("Transcript");
    app.press("Remake captions");
    app.picture("captions-pieces-remake");
    assert!(app.says("The 2 pieces stay where they are, with their keys."));
    app.press("Remake");
    app.wait();
    assert_eq!(captions_spans(&mut app), pieces);
}

#[test]
fn a_key_fades_the_captions_in_the_viewer() {
    let talk = Talk::new();
    let mut app = made(&talk);
    select(&mut app);
    seek(&mut app, "1.33");
    flip(&mut app, "Add a key for opacity");
    app.picture("captions-keys-first");
    seek(&mut app, "4.66");
    typed(&mut app, "Opacity", "0");
    app.until("two keys", |app| {
        item(app)["keys"]
            .as_array()
            .is_some_and(|keys| keys.len() == 2)
    });
    app.picture("captions-keys-last");
}

#[test]
fn a_word_is_fixed_a_card_is_split_and_joined_from_the_inspector() {
    let talk = Talk::new();
    let mut app = made(&talk);
    select(&mut app);
    open_card(&mut app, "the quiet");
    app.press("Fix quiet");
    app.write("calm");
    app.key("return");
    app.until("the fix", |app| {
        item(app)["edits"] == json!([{ "word": 5, "text": "calm" }])
    });
    app.picture("captions-fixed");
    let fixed = named(&mut app, "calm, the transcript says");
    app.click(fixed);
    app.key("escape");
    app.press("Start a card here");
    app.until("the break", |app| item(app)["breaks"] == json!([5]));
    app.key("cmd+z");
    app.key("cmd+z");
    app.until("as made", |app| item(app)["edits"].is_null());
}

#[test]
fn an_empty_or_same_word_changes_nothing_by_accident() {
    let talk = Talk::new();
    let mut app = made(&talk);
    select(&mut app);
    open_card(&mut app, "the quiet");
    let before = revision(&mut app);
    app.press("Fix quiet");
    app.write("other");
    app.key("escape");
    app.press("Fix quiet");
    app.key("return");
    app.wait();
    assert_eq!(revision(&mut app), before);
}

#[test]
fn a_double_click_on_a_card_goes_to_its_words() {
    let talk = Talk::new();
    let mut app = made(&talk);
    select(&mut app);
    let at = on_captions(&mut app, 150.0);
    app.double_click(at);
    app.wait();
    let frame = app.number("frame");
    assert!((120.0..=150.0).contains(&frame), "{frame}");
    assert!(app.find("Fix Boats").is_some());
}

#[test]
fn remade_captions_keep_the_fixes() {
    let talk = Talk::new();
    let mut app = made(&talk);
    select(&mut app);
    open_card(&mut app, "the quiet");
    app.press("Fix quiet");
    app.write("calm");
    app.key("return");
    app.press("Transcript");
    app.press("Remake captions");
    app.press("Remake");
    app.wait();
    select(&mut app);
    assert_eq!(
        item(&mut app)["edits"],
        json!([{ "word": 5, "text": "calm" }])
    );
}

fn last(app: &mut App, start: &str) -> At {
    let mut nodes = app.tree().into_iter();
    let node = nodes.rfind(|node| {
        let name = node["name"].as_str();
        name.is_some_and(|name| name.starts_with(start))
    });
    middle(&node.unwrap_or_else(|| panic!("nothing begins with {start:?}")))
}

#[test]
fn the_words_become_a_file_and_an_old_one_is_replaced_only_when_told() {
    let talk = Talk::new();
    let mut app = made(&talk);
    app.press("Export");
    let choice = last(&mut app, "Subtitles file");
    app.click(choice);
    app.press(".srt");
    app.picture("export-subtitles");
    app.press("Write only the subtitles file");
    app.until("written", |app| app.state()["toast"].is_string());
    let toast = app.state()["toast"].as_str().unwrap().to_string();
    assert!(toast.contains(".srt"), "{toast}");
    let file = find_file(&talk, &app, "srt");
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("1\n00:00:0"), "{text}");
    assert!(text.contains("harbour"), "{text}");
    fs::write(&file, "mine").unwrap();
    app.press("Write only the subtitles file");
    app.wait();
    assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
    app.picture("export-subtitles-exists");
    app.press("Replace it");
    app.until("replaced", |_| fs::read_to_string(&file).unwrap() == text);
}

pub fn find_file(talk: &Talk, app: &App, ending: &str) -> std::path::PathBuf {
    let folders = [
        app.home().join("Movies"),
        talk.place.path(),
        talk.place.film(),
    ];
    let files = folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok());
    let mut files = files.flatten().flatten().map(|file| file.path());
    files
        .find(|path| path.to_string_lossy().ends_with(ending))
        .expect("the file")
}

#[test]
fn a_film_without_captions_has_no_file_to_write() {
    let talk = Talk::new();
    let mut app = talk.read();
    app.press("Export");
    assert!(app.find("Write only the subtitles file").is_none());
}

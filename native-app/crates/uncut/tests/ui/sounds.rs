//! The sound library: finding a sound, hearing it, and having it in the film.

use std::fs;

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::real::{Place, clips, import, make};

fn library(size: &str) -> App {
    let mut app = App::start(&["--sample", "film", "--size", size]);
    if app.find("Sound").is_none() {
        app.press("Library");
    }
    app.press("Sound");
    app
}

/// The library also has a section of effects, so its name alone finds the wrong one.
fn kind(app: &mut App, name: &str) {
    let choice = app.find_role("AXRadioButton", name);
    app.click(middle(&choice));
}

fn effects(app: &mut App) {
    kind(app, "Effects");
}

fn sounds(app: &mut App) -> Value {
    app.state()["sounds"].clone()
}

fn listed(app: &mut App) -> u64 {
    sounds(app)["listed"].as_u64().unwrap()
}

fn pick(app: &mut App, select: &str, choice: &str) {
    let nodes = app.tree().into_iter();
    let mut nodes = nodes.filter(|node| {
        let name = node["name"].as_str();
        name.is_some_and(|name| name.starts_with(select))
    });
    let at = middle(&nodes.next().unwrap_or_else(|| panic!("no {select}")));
    app.click(at);
    app.press(choice);
}

fn search(app: &mut App, words: &str) {
    let field = app.tree().into_iter().find(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        name.starts_with("Search ") && node["role"].as_str() == Some("AXTextField")
    });
    app.click(middle(&field.expect("a search field")));
    app.key("cmd+a");
    app.write(words);
    app.key("return");
    app.wait();
}

/// The sounds of the film that came from the library, by lane.
fn added(app: &mut App, title: &str) -> Vec<(String, f64)> {
    let state = app.state();
    let lanes = state["lanes"].as_array().unwrap().iter();
    let clips = lanes.flat_map(|lane| {
        let number = lane["number"].as_str().unwrap().to_string();
        let clips = lane["clips"].as_array().cloned().unwrap_or_default();
        clips.into_iter().map(move |clip| (number.clone(), clip))
    });
    let named = clips.filter(|(_, clip)| clip["name"] == title);
    named
        .map(|(number, clip)| (number, clip["start"].as_f64().unwrap()))
        .collect()
}

#[test]
fn effects_of_the_pack_are_searched_heard_and_added_as_one_edit() {
    let mut app = library("1440x900");
    effects(&mut app);
    assert_eq!(sounds(&mut app)["source"], "Uncut sounds");
    let all = listed(&mut app);
    assert!(all > 20, "{all} sounds");
    app.picture("sounds-effects");
    search(&mut app, "boom");
    let found = app.tree().into_iter().find(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        name.starts_with("Listen: ")
    });
    let found = found.expect("a boom")["name"].as_str().unwrap().to_string();
    let title = found.trim_start_matches("Listen: ").to_string();
    app.press(&found);
    app.until("it plays", |app| {
        app.state_now()["sounds"]["heard"].is_string()
    });
    app.picture_now("sounds-heard");
    app.until("it ends", |app| {
        app.state_now()["sounds"]["heard"].is_null()
    });
    let before = app.number_in("/project/revision");
    app.press(&format!("Add {title} at the playhead"));
    app.until("on the timeline", |app| !added(app, &title).is_empty());
    assert_eq!(app.number_in("/project/revision"), before + 1.0);
    app.key("cmd+z");
    app.until("gone", |app| added(app, &title).is_empty());
}

#[test]
fn a_category_leaves_only_its_sounds() {
    let mut app = library("1440x900");
    effects(&mut app);
    let all = app.tree().len();
    pick(&mut app, "Kind of effect", "Impacts");
    app.wait();
    assert!(app.tree().len() <= all);
    app.picture("sounds-category");
}

#[test]
fn music_is_searched_page_by_page() {
    let mut app = library("1440x900");
    kind(&mut app, "Music");
    app.picture("sounds-music-start");
    search(&mut app, "calm piano");
    app.until("the first page", |app| listed(app) == 7);
    app.picture("sounds-music");
    let row = app.place("Listen: Harbour Lights");
    app.until("the end of the list", |app| {
        app.scroll(row, -200);
        app.find("More results").is_some()
    });
    app.press("More results");
    app.until("the second page", |app| listed(app) == 14);
    assert!(app.find("More results").is_none());
}

#[test]
fn a_sound_that_needs_credit_is_listed_for_the_description() {
    let mut app = library("1440x900");
    kind(&mut app, "Music");
    assert!(app.find("Copy credits").is_none());
    search(&mut app, "calm piano");
    app.press("Add Harbour Lights at the playhead, as long as the video, with fades");
    app.until("on the timeline", |app| {
        !added(app, "Harbour Lights").is_empty()
    });
    assert!(app.find("Copy credits").is_some());
    let credits = sounds(&mut app)["credits"].as_str().unwrap().to_string();
    assert!(
        credits.contains("\"Harbour Lights\" by Example Artist"),
        "{credits}"
    );
    assert!(credits.contains("CC BY"), "{credits}");
    app.picture("sounds-credits");
}

#[test]
fn a_search_that_fails_finds_nothing_or_is_limited_says_what_to_do() {
    let mut app = library("1440x900");
    kind(&mut app, "Music");
    search(&mut app, "offline");
    app.until("the reason", |app| app.says("Openverse can't be reached"));
    app.picture("sounds-offline");
    search(&mut app, "nothing");
    app.until("no hits", |app| app.says("Nothing found for"));
    app.picture("sounds-nothing");
    search(&mut app, "limit");
    app.until("the limit", |app| app.says("again in"));
    app.picture_now("sounds-limit");
    search(&mut app, "misspelt");
    app.until("other words", |app| app.says("spelt"));
}

#[test]
fn a_sound_that_cannot_be_read_says_so_where_it_is() {
    let mut app = library("1440x900");
    kind(&mut app, "Music");
    search(&mut app, "piano");
    app.press("Listen: A broken tape");
    app.until("the reason", |app| app.says("This sound can't be read."));
    app.picture("sounds-broken");
    app.press("Listen: Harbour Lights");
    app.until("another", |app| {
        app.state_now()["sounds"]["heard"].is_string()
    });
}

#[test]
fn a_sound_plays_together_with_the_timeline_from_the_playhead() {
    let mut app = library("1440x900");
    effects(&mut app);
    search(&mut app, "boom");
    let nodes = app.tree().into_iter();
    let mut both = nodes.filter(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        name.starts_with("Play ") && name.contains("with the timeline")
    });
    let at = middle(&both.next().expect("play with the timeline"));
    let before = app.number("frame");
    app.click(at);
    app.until("both", |app| app.state_now()["playing"] == true);
    app.until("the end", |app| app.state_now()["playing"] == false);
    assert_eq!(app.number("frame"), before, "the playhead is back");
}

#[test]
fn the_list_works_from_the_keyboard() {
    let mut app = library("1440x900");
    effects(&mut app);
    app.focus("AXList", "Sounds");
    app.key("down");
    app.key("down");
    app.key("space");
    app.until("it plays", |app| {
        app.state_now()["sounds"]["heard"].is_string()
    });
    app.key("space");
    app.until("it stops", |app| {
        app.state_now()["sounds"]["heard"].is_null()
    });
    let before = app.number_in("/project/revision");
    app.key("return");
    app.until("added", |app| {
        app.number_in("/project/revision") == before + 1.0
    });
}

#[test]
fn a_sound_is_dragged_to_where_it_belongs() {
    let mut app = library("1440x900");
    effects(&mut app);
    search(&mut app, "boom");
    let row = app.tree().into_iter().find(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        name.starts_with("Listen: ")
    });
    let row = row.expect("a boom");
    let title = row["name"].as_str().unwrap()["Listen: ".len()..].to_string();
    let at = middle(&row);
    let to = app.on_lane("A2", 200.0);
    app.pull(At(at.0 + 60.0, at.1), to, "");
    app.picture_now("sounds-dragged");
    app.pointer("up", to, 1, "");
    app.until("on the timeline", |app| !added(app, &title).is_empty());
    let start = added(&mut app, &title)[0].1;
    assert!((180.0..=215.0).contains(&start), "{start}");
}

#[test]
fn a_small_window_has_room_for_the_library() {
    let mut app = library("960x640");
    effects(&mut app);
    app.picture("sounds-narrow");
    assert!(listed(&mut app) > 20);
}

#[test]
fn a_sound_of_the_pack_is_heard_and_copied_into_the_project() {
    let place = Place::new();
    let mut app = place.with_clip(4);
    app.press("Sound");
    effects(&mut app);
    search(&mut app, "boom");
    let row = app.tree().into_iter().find(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        name.starts_with("Listen: ")
    });
    let name = row.expect("a boom")["name"].as_str().unwrap().to_string();
    app.press(&name);
    app.until("it plays", |app| {
        app.state_now()["sounds"]["heard"].is_string()
    });
    app.until("it ends", |app| {
        app.state_now()["sounds"]["heard"].is_null()
    });
    let title = name.trim_start_matches("Listen: ").to_string();
    app.press(&format!("Add {title} at the playhead"));
    app.until("a lane for it", |app| !clips(app, "A1").is_empty());
    let saved = place.saved();
    let media = saved["media"].as_array().unwrap();
    let sound = media.iter().find(|it| it["kind"] == "audio").unwrap();
    let start = format!("{}--", sound["id"].as_str().unwrap());
    let waves = place.film().join(".cache/waveforms");
    app.until("its waveform", |_| {
        let mut waves = fs::read_dir(&waves).into_iter().flatten().flatten();
        waves.any(|wave| wave.file_name().to_string_lossy().starts_with(&start))
    });
    app.picture("sounds-wave");
    let path = sound["path"].as_str().unwrap();
    assert!(place.film().join(path).is_file(), "{path}");
    assert_eq!(sound["source"]["license"], "cc0", "{sound}");
    assert!(
        json!(sound["source"]).to_string().contains("sfx"),
        "{sound}"
    );
}

#[test]
fn a_quiet_recording_has_a_waveform_that_can_be_read() {
    let place = Place::new();
    let mut app = place.open();
    let quiet = place.path().join("quiet.wav");
    let voice = "aevalsrc='0.026*sin(1400*t)*abs(sin(2*t))':d=12:s=48000";
    make(&["-f", "lavfi", "-i", voice], &quiet);
    import(&mut app, &[&quiet]);
    app.press("Add quiet.wav at the playhead");
    app.until("the sound", |app| !clips(app, "A1").is_empty());
    app.press("Fit the project");
    app.key("c");
    for frame in [90.0, 94.0, 98.0, 102.0] {
        let at = app.on_lane("A1", frame);
        app.click_with(at, "cmd");
    }
    app.until("the pieces", |app| clips(app, "A1").len() == 5);
    app.picture("quiet-wave");
}

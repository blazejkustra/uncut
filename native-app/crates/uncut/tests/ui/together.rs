//! One film through all of it: cut by its words, captioned, slipped, rolled, mixed. Undone to the
//! start and done again.
//!
//! With `UNCUT_FILMS` naming a folder, the film stays there as `before.uncut` and `after.uncut` for
//! `judge/ts/window-check.ts`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::app::{App, middle};
use crate::captions::{item, make, open_card, select};
use crate::finding::music;
use crate::real::{clips, import};
use crate::talk::{Talk, count, word};

fn copy(film: &Path, name: &str) {
    let Some(folder) = std::env::var_os("UNCUT_FILMS").map(PathBuf::from) else {
        return;
    };
    let to = folder.join(name);
    fs::remove_dir_all(&to).ok();
    let copied = Command::new("cp").arg("-Rc").arg(film).arg(to).status();
    assert!(copied.unwrap().success());
}

/// The film without what each edit changes by itself.
fn contents(talk: &Talk) -> Value {
    let mut saved = talk.place.saved();
    saved.as_object_mut().unwrap().remove("revision");
    saved
}

fn cut_by_words(app: &mut App) {
    let (from, to) = (word(app, 5), word(app, 6));
    app.drag(from, to, "");
    app.press("Cut the selected words");
    app.until("the cut", |app| count(app) == 10);
    app.press("Remove fillers");
    app.until("no filler", |app| count(app) == 9);
}

fn caption(app: &mut App) {
    make(app);
    select(app);
    app.press("Karaoke");
    open_card(app, "Boats");
    app.press("Fix Boats");
    app.write("Ships");
    app.key("return");
    app.until("the fix", |app| item(app)["edits"][0]["text"] == "Ships");
}

fn slip_and_roll(app: &mut App) {
    let at = app.on_lane("V1", 150.0);
    app.key("c");
    app.click(at);
    app.key("y");
    let (from, to) = (app.on_lane("V1", 160.0), app.on_lane("V1", 166.0));
    app.drag(from, to, "");
    app.key("n");
    let (from, to) = (app.on_lane("V1", 149.0), app.on_lane("V1", 144.0));
    app.drag(from, to, "");
    app.key("v");
}

fn mix(app: &mut App) {
    app.press("Mixer");
    let add = app.tree().into_iter().rfind(|node| {
        let name = node["name"].as_str().unwrap_or_default();
        name.starts_with("Add an effect to")
    });
    app.click(middle(&add.expect("a strip")));
    app.press("Ducking");
    let target = app.place("Target loudness");
    app.double_click(target);
    app.key("cmd+a");
    app.write("-18");
    app.key("return");
    app.press("Mixer");
}

#[test]
fn a_film_goes_through_all_of_it_and_back() {
    let talk = Talk::new();
    copy(&talk.place.film(), "before.uncut");
    let song = music(&talk.place.path());
    let mut app = talk.read();
    let start = contents(&talk);
    cut_by_words(&mut app);
    caption(&mut app);
    slip_and_roll(&mut app);
    app.press("Media");
    import(&mut app, &[&song]);
    app.press("Add song.wav at the playhead");
    app.until("the song", |app| !clips(app, "A2").is_empty());
    mix(&mut app);
    app.picture("together");
    let end = contents(&talk);
    assert_ne!(start, end);
    let mut undone = 0;
    while contents(&talk) != start {
        app.key("cmd+z");
        app.wait();
        undone += 1;
        assert!(undone < 40, "never back at the start");
    }
    assert!(undone >= 9, "{undone} edits");
    for _ in 0..undone {
        app.key("shift+cmd+z");
    }
    app.until("all of it again", |_| contents(&talk) == end);
    assert_eq!(app.state()["project"]["canRedo"], json!(false));
    assert!(app.quit());
    copy(&talk.place.film(), "after.uncut");
}

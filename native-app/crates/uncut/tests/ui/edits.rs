//! Edits of a film whose titles and free sounds have to stay with their clips.

use std::path::Path;

use serde_json::{Value, json};
use uncut_model::{Canvas, JsonField as _};
use uncut_store::format_note;

use crate::app::{App, middle};
use crate::controls::write_tracks;
use crate::effects::show_group;
use crate::notes::drop_notes;
use crate::properties::seek;
use crate::real::{Place, clips, import, make};

/// Clips of 3, 5 and 7 seconds, one after another, with their linked sounds.
pub fn film(place: &Place) -> App {
    let mut app = place.open();
    let files = [3, 5, 7].map(|seconds| place.clip(&format!("take-{seconds}.mp4"), seconds));
    let files = files.each_ref().map(|file| file.as_path());
    import(&mut app, &files);
    for (index, seconds) in [3, 5, 7].iter().enumerate() {
        app.press(&format!(
            "Add take-{seconds}.mp4 to the end of the main track"
        ));
        app.until("on the timeline", |app| clips(app, "V1").len() == index + 1);
    }
    app.press("Fit the project");
    app
}

fn voice(place: &Place) -> std::path::PathBuf {
    let path = place.path().join("voice.wav");
    make(&["-f", "lavfi", "-i", "sine=f=300:r=48000:d=2"], &path);
    path
}

pub fn drop_on(app: &mut App, (lane, frame): (&str, f64), file: &Path, hovers: bool) {
    let at = app.on_lane(lane, frame);
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": [file], "hovers": hovers }));
}

fn starts(app: &mut App) -> Vec<(String, f64)> {
    let state = app.state();
    let lanes = state["lanes"].as_array().unwrap().iter();
    let clips = lanes.flat_map(|lane| lane["clips"].as_array().unwrap());
    let start = |clip: &Value| {
        let name = clip["name"].as_str().unwrap().to_string();
        (name, clip["start"].as_f64().unwrap())
    };
    clips.map(start).collect()
}

fn start_of(app: &mut App, name: &str) -> f64 {
    let all = starts(app);
    let found = all.iter().find(|(it, _)| it == name);
    found.unwrap_or_else(|| panic!("no {name} among {all:?}")).1
}

/// Undoes the last edit and does it again: the file is what it was both times.
fn undo_and_redo(app: &mut App, place: &Place, before: &Value) {
    let after = place.saved();
    assert_ne!(after["tracks"], before["tracks"]);
    app.key("cmd+z");
    app.until("undone", |_| place.saved() == *before);
    app.key("shift+cmd+z");
    app.until("done again", |_| place.saved() == after);
}

pub fn edit(app: &mut App, place: &Place, change: impl FnOnce(&mut App)) {
    let before = place.saved();
    change(app);
    app.until("another project", |_| place.saved() != before);
    app.wait();
    undo_and_redo(app, place, &before);
}

#[test]
fn a_dropped_file_lands_where_its_line_was_on_a_lane_with_room() {
    let place = Place::new();
    let clip = place.clip("shot.mp4", 4);
    let canvas = Canvas::from_value(place.saved()["canvas"].clone()).unwrap();
    let note = place.film().join(".cache/match-first-clip");
    std::fs::write(note, format_note(&canvas)).unwrap();
    let mut app = place.open();
    for _ in 0..2 {
        edit(&mut app, &place, |app| {
            drop_on(app, ("A1", 60.0), &clip, false);
            app.until("the clip", |app| clips(app, "V1").len() == 1);
        });
        assert_eq!(place.saved()["canvas"]["width"], 640);
        app.key("cmd+z");
        app.until("gone", |app| clips(app, "V1").is_empty());
        assert_eq!(place.saved()["canvas"]["width"], 1920);
    }
    app.key("shift+cmd+z");
    app.until("back", |app| clips(app, "V1").len() == 1);
    assert_eq!(clips(&mut app, "A1").len(), 1);
    let voice = voice(&place);
    drop_on(&mut app, ("A1", 40.0), &voice, true);
    app.picture("sound-over-another");
    let line = app.number_in("/incoming/snapped");
    edit(&mut app, &place, |app| {
        drop_on(app, ("A1", 40.0), &voice, false);
    });
    assert!((line - 40.0).abs() < 4.0, "the line is at {line}");
    assert_eq!(clips(&mut app, "A2")[0]["start"], line);
    app.picture("sound-on-the-next-lane");
    let film = place.clip("take-3.mp4", 3);
    edit(&mut app, &place, |app| {
        drop_on(app, ("A2", 110.0), &film, false);
        app.until("a word about it", |app| {
            app.says("Only the sound of take-3.mp4 was added. Drop on V1 to bring its picture too.")
        });
        app.picture("only-the-sound");
    });
    assert_eq!(clips(&mut app, "V1").len(), 1);
}

#[test]
fn titles_and_free_sounds_move_with_the_clips_they_stand_over() {
    let place = Place::new();
    let mut app = film(&place);
    let voice = voice(&place);
    drop_on(&mut app, ("A1", 300.0), &voice, false);
    app.until("a voice", |app| {
        starts(app).iter().any(|it| it.0 == "voice.wav")
    });
    let at = app.on_lane("V1", 320.0);
    app.click(at);
    let ruler = crate::context::at_ruler(&mut app, 320.0);
    app.click(ruler);
    app.press("Titles");
    app.press("Add title at the playhead");
    app.until("a title", |app| !clips(app, "V2").is_empty());
    let title = clips(&mut app, "V2")[0]["name"]
        .as_str()
        .unwrap()
        .to_string();
    let was = (start_of(&mut app, &title), start_of(&mut app, "voice.wav"));
    app.picture("before-the-delete");
    edit(&mut app, &place, |app| {
        let at = app.on_lane("V1", 30.0);
        app.click(at);
        app.key("shift+delete");
        app.until("one clip less", |app| clips(app, "V1").len() == 2);
    });
    app.picture("after-the-delete");
    let now = (start_of(&mut app, &title), start_of(&mut app, "voice.wav"));
    assert_eq!(now, (was.0 - 90.0, was.1 - 90.0));
    let take = place.path().join("take-3.mp4");
    edit(&mut app, &place, |app| {
        drop_on(app, ("V1", 5.0), &take, false);
        app.until("three clips", |app| clips(app, "V1").len() == 3);
    });
    app.picture("after-the-insert");
    let back = (start_of(&mut app, &title), start_of(&mut app, "voice.wav"));
    assert_eq!(back, was);
}

#[test]
fn shift_click_leaves_the_sounds_when_linked_selection_is_off() {
    let place = Place::new();
    let mut app = film(&place);
    for (linking, count) in [(true, 6), (false, 3)] {
        if app.state()["linking"] != linking {
            app.press("Linked selection");
        }
        let (first, last) = (app.on_lane("V1", 30.0), app.on_lane("V1", 400.0));
        app.click(first);
        app.click_with(last, "shift");
        assert_eq!(app.selected().len(), count);
    }
    app.picture("shift-click");
}

#[test]
fn a_sound_deleted_alone_or_with_its_track_leaves_its_clip_silent() {
    let place = Place::new();
    let mut app = film(&place);
    app.press("Linked selection");
    for key in ["delete", "shift+delete", "cmd+x"] {
        let sound = app.on_lane("A1", 150.0);
        app.click(sound);
        edit(&mut app, &place, |app| app.key(key));
        assert_eq!(clips(&mut app, "V1").len(), 3, "{key}");
        assert_eq!(clips(&mut app, "A1").len(), 2, "{key}");
        app.key("cmd+z");
        app.wait();
    }
    app.press("Linked selection");
    let before = place.saved();
    let head = app.place("A1, Audio");
    app.right_click(head);
    let delete = middle(&app.find_role("AXMenuItem", "Delete track"));
    edit(&mut app, &place, |app| {
        app.click(delete);
        app.until("what went", |app| {
            app.state()["toast"] == "Audio deleted, with 3 sounds."
        });
    });
    assert!(app.find("A1, Audio").is_none());
    let pictures = |project: &Value| {
        let tracks = project["tracks"].as_array().unwrap().iter();
        let main = tracks.clone().find(|track| track["role"] == "main");
        main.unwrap()["items"].clone()
    };
    assert_eq!(pictures(&place.saved()), pictures(&before));
    app.picture("silent-clips");
}

#[test]
fn the_time_field_takes_frames_and_says_what_it_takes() {
    let place = Place::new();
    let mut app = film(&place);
    seek(&mut app, "30f");
    assert_eq!(app.number("frame"), 30.0);
    seek(&mut app, "abc");
    assert_eq!(app.number("frame"), 30.0);
    let words = app.state()["toast"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(words.starts_with("Type a time such as"), "{words}");
    app.picture("time-refused");
}

#[test]
fn review_notes_move_with_their_shots_and_say_when_theirs_is_gone() {
    let place = Place::new();
    let mut app = film(&place);
    let comment = |id: &str, seconds: f64| json!({ "id": id, "seconds": seconds, "text": format!("Note {id}") });
    let notes = json!({
        "format": "uncut.review-notes/1", "reviewId": "r1",
        "comments": [comment("a", 2.0), comment("b", 4.0), comment("c", 12.0)],
    });
    drop_notes(&mut app, &place, &notes);
    app.until("the notes", |_| place.saved()["reviewNotes"].is_array());
    app.wait();
    app.picture("notes-before");
    edit(&mut app, &place, |app| {
        let at = app.on_lane("V1", 30.0);
        app.click(at);
        app.key("shift+delete");
    });
    let frames = |place: &Place| {
        let notes = place.saved()["reviewNotes"].as_array().unwrap().clone();
        notes
            .iter()
            .map(|note| note["frame"].as_f64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(frames(&place), [0.0, 30.0, 270.0]);
    app.picture("notes-after");
    app.press("Note at 0:00: Note a. Its shot isn't in the film any more");
    assert_eq!(app.number("frame"), 0.0);
    app.press("Note at 0:09: Note c");
    assert_eq!(app.number("frame"), 270.0);
}

#[test]
fn a_transition_longer_than_the_spare_frames_says_how_long_it_is() {
    let place = Place::new();
    film(&place).quit();
    write_tracks(&place, |tracks| {
        let used = |track: &&mut Value| track["items"].as_array().unwrap().len() == 3;
        for track in tracks.iter_mut().filter(used) {
            let is_audio = track["kind"] == "audio";
            let items = track["items"].as_array_mut().unwrap();
            items[0]["duration"] = json!(88);
            items[1]["in"] = json!(2);
            items[1]["duration"] = json!(148);
            if is_audio {
                items[1]["start"] = json!(88);
                items[2]["start"] = json!(236);
            }
        }
    });
    let mut app = place.open();
    app.press("Fit the project");
    let at = app.on_lane("V1", 88.0);
    app.click(at);
    app.press("Effects");
    show_group(&mut app, "All effects", "Transitions");
    edit(&mut app, &place, |app| {
        app.press("Wipe");
        app.until("a word about it", |app| {
            app.says("4 frames: the clips have no more to give.")
        });
        app.picture("a-short-transition");
    });
}

#[test]
fn clips_nest_with_their_sounds_and_the_sequence_opens() {
    let place = Place::new();
    let mut app = film(&place);
    let count = |app: &mut App| (clips(app, "V1").len(), clips(app, "A1").len());
    let (first, last) = (app.on_lane("V1", 150.0), app.on_lane("V1", 350.0));
    app.click(first);
    app.click_with(last, "shift");
    edit(&mut app, &place, |app| {
        app.right_click(first);
        app.press("Nest");
    });
    assert_eq!(count(&mut app), (2, 1));
    app.picture("nested");
    app.double_click(first);
    app.until("the sequence", |app| app.find("Back to Film").is_some());
    assert_eq!(count(&mut app), (2, 2));
    app.wait();
    app.picture("sequence-opened");
    edit(&mut app, &place, |app| {
        let at = app.on_lane("V1", 30.0);
        app.click(at);
        app.key("shift+delete");
        app.until("one clip less", |app| clips(app, "V1").len() == 1);
    });
    app.press("Back to Film");
    app.until("the film", |app| app.find("Back to Film").is_none());
    let nested = clips(&mut app, "V1")[1].clone();
    assert_eq!(
        (nested["start"].as_f64(), nested["duration"].as_f64()),
        (Some(90.0), Some(210.0))
    );
    edit(&mut app, &place, |app| {
        let at = app.on_lane("V1", 150.0);
        app.right_click(at);
        app.press("Unnest");
    });
    assert_eq!(count(&mut app), (2, 2));
    assert_eq!(start_of(&mut app, "take-7.mp4"), 90.0);
    app.picture("unnested");
}

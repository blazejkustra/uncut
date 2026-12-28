//! What the timeline's menu, its keys and the library do in an opened sequence, with clips of the
//! film around it.

use std::collections::HashSet;

use serde_json::Value;

use crate::app::{App, At, middle};
use crate::context::at_ruler;
use crate::edits::film;
use crate::real::{Place, clips};

type Step = (&'static str, fn(&mut App));

fn choose(app: &mut App, names: &[&str]) {
    for name in names {
        let tree = app.tree();
        let mut items = tree.iter().filter(|node| node["role"] == "AXMenuItem");
        let item = items.find(|node| node["name"].as_str().is_some_and(|it| it.starts_with(name)));
        app.click(middle(
            item.unwrap_or_else(|| panic!("no {name} in the menu")),
        ));
    }
}

fn on_clip(app: &mut App, (lane, frame): (&str, f64), names: &[&str]) {
    let at = app.on_lane(lane, frame);
    app.click(at);
    app.right_click(at);
    choose(app, names);
}

fn on_head(app: &mut App, track: &str, names: &[&str]) {
    let head = app.place(track);
    app.right_click(head);
    choose(app, names);
}

fn key_on_first(app: &mut App, key: &str) {
    let at = app.on_lane("V1", 60.0);
    app.click(at);
    app.key(key);
}

fn from_the_library(app: &mut App, name: &str, lane: &str) {
    let tile = app.place(name);
    let to = app.on_lane(lane, 152.0);
    app.drag(tile, to, "");
}

const STEPS: &[Step] = &[
    ("split", |app| key_on_first(app, "cmd+b")),
    ("split all", |app| app.key("shift+cmd+k")),
    ("duplicate", |app| key_on_first(app, "cmd+d")),
    ("paste", |app| {
        key_on_first(app, "cmd+c");
        app.key("cmd+v");
    }),
    ("cut", |app| key_on_first(app, "cmd+x")),
    ("delete", |app| key_on_first(app, "delete")),
    ("close up", |app| key_on_first(app, "shift+delete")),
    ("add", |app| {
        app.press("Add take-3.mp4 to the end of the main track");
    }),
    ("video from the library", |app| {
        from_the_library(app, "take-3.mp4, 0:03", "V1")
    }),
    ("sound from the library", |app| {
        from_the_library(app, "take-3.mp4, 0:03", "A1")
    }),
    ("speed", |app| on_clip(app, ("V1", 60.0), &["Speed", "2×"])),
    ("replace", |app| {
        on_clip(app, ("V1", 60.0), &["Replace with", "take-3.mp4"])
    }),
    ("unlink", |app| on_clip(app, ("V1", 60.0), &["Unlink"])),
    ("lock", |app| on_clip(app, ("V1", 60.0), &["Lock"])),
    ("mute", |app| on_clip(app, ("A1", 60.0), &["Mute"])),
    ("title", |app| {
        app.press("Titles");
        app.press("Add title at the playhead");
        app.press("Media");
    }),
    ("video track", |app| {
        on_head(app, "V1, Main", &["Add track", "Video track"])
    }),
    ("text track", |app| {
        on_head(app, "V1, Main", &["Add track", "Text track"])
    }),
    ("audio track", |app| {
        on_head(app, "V1, Main", &["Add track", "Audio track"])
    }),
    ("mute a track", |app| on_head(app, "A1, Audio", &["Mute"])),
    ("delete a track", |app| {
        on_head(app, "A2, Audio 2", &["Delete track"])
    }),
];

/// `from_middle`: where the item is in the picture.
fn on_picture(app: &mut App, frame: f64, from_middle: At, name: &str) {
    let ruler = at_ruler(app, frame);
    app.click(ruler);
    app.wait();
    let picture = app.place("Preview");
    app.right_click(At(picture.0 + from_middle.0, picture.1 + from_middle.1));
    choose(app, &[name]);
}

const TITLE: At = At(-270.0, -24.0);

fn select_overlays(app: &mut App) {
    let (title, clip) = (app.on_lane("V3", 100.0), app.on_lane("V2", 200.0));
    app.click(title);
    app.click_with(clip, "cmd");
}

/// Puts a clip with its sound and a title over the main track.
fn add_overlays(app: &mut App) {
    on_head(app, "V1, Main", &["Add track", "Video track"]);
    app.wait();
    from_the_library(app, "take-3.mp4, 0:03", "V2");
    app.press("Titles");
    app.press("Add title at the playhead");
    app.press("Media");
    app.until("the title", |app| clips(app, "V3").len() == 1);
    app.wait();
}

const OVER_THE_MAIN_TRACK: &[Step] = &[
    ("group", |app| {
        select_overlays(app);
        let clip = app.on_lane("V2", 200.0);
        app.right_click(clip);
        choose(app, &["Arrange", "Group"]);
    }),
    ("put on main", |app| {
        on_clip(app, ("V2", 200.0), &["Put on the main track"])
    }),
    ("clip forward", |app| {
        on_picture(app, 200.0, At(0.0, 0.0), "Bring forward")
    }),
    ("title backward", |app| {
        on_picture(app, 100.0, TITLE, "Send backward")
    }),
    ("delete its track", |app| {
        on_head(app, "V2, Video", &["Delete track"])
    }),
];

/// Gives the clip over the main track its own sound back.
fn bring_sound_back(app: &mut App) {
    on_head(app, "A2, Audio 2", &["Delete track"]);
    app.wait();
    on_clip(app, ("V2", 200.0), &["Unmute"]);
    app.wait();
}

const WITH_ITS_OWN_SOUND: &[Step] = &[
    ("detach audio", |app| {
        on_clip(app, ("V2", 200.0), &["Detach audio"])
    }),
    ("put on main with its sound", |app| {
        on_clip(app, ("V2", 200.0), &["Put on the main track"])
    }),
];

fn links_of(tracks: &Value) -> HashSet<String> {
    let items = tracks.as_array().unwrap().iter();
    let items = items.flat_map(|track| track["items"].as_array().unwrap());
    items
        .filter_map(|item| Some(item["link"].as_str()?.to_string()))
        .collect()
}

/// Makes the edit, takes it back, does it again and takes it back. Answers why it wasn't made.
fn try_step(app: &mut App, place: &Place, step: fn(&mut App)) -> Result<(), String> {
    let before = place.saved();
    step(app);
    app.wait();
    let after = place.saved();
    if after == before {
        return Err(app.state()["toast"].to_string());
    }
    let [inside, film] = [&after["sequences"][0]["tracks"], &after["tracks"]].map(links_of);
    assert!(inside.is_disjoint(&film), "{inside:?} and {film:?}");
    for (key, project) in [
        ("cmd+z", &before),
        ("shift+cmd+z", &after),
        ("cmd+z", &before),
    ] {
        app.key(key);
        app.until(key, |_| place.saved() == *project);
    }
    app.wait();
    Ok(())
}

#[test]
fn every_edit_of_the_timeline_works_in_a_sequence_with_clips_around_it() {
    let place = Place::new();
    let mut app = film(&place);
    let (first, last) = (app.on_lane("V1", 150.0), app.on_lane("V1", 350.0));
    app.click(first);
    app.click_with(last, "shift");
    app.right_click(first);
    choose(&mut app, &["Nest"]);
    app.until("a sequence", |app| clips(app, "V1").len() == 2);
    app.click(first);
    app.key("cmd+c");
    app.double_click(first);
    app.until("it is open", |app| app.find("Back to Film").is_some());
    app.press("Fit the project");
    let ruler = at_ruler(&mut app, 60.0);
    app.click(ruler);
    on_head(&mut app, "A1, Audio", &["Add track", "Audio track"]);
    app.until("a second track", |app| app.find("A2, Audio 2").is_some());
    let in_itself = try_step(&mut app, &place, |app| app.key("cmd+v"));
    assert!(in_itself.unwrap_err().contains("can't play itself"));
    let mut refused = Vec::new();
    let mut try_all = |app: &mut App, steps: &[Step]| {
        for (name, step) in steps {
            if let Err(why) = try_step(app, &place, *step) {
                refused.push(format!("{name}: {why}"));
            }
        }
    };
    try_all(&mut app, STEPS);
    add_overlays(&mut app);
    app.picture("overlays");
    try_all(&mut app, OVER_THE_MAIN_TRACK);
    bring_sound_back(&mut app);
    app.picture("own-sound");
    try_all(&mut app, WITH_ITS_OWN_SOUND);
    assert!(refused.is_empty(), "{refused:#?}");
    let nothing_left = try_step(&mut app, &place, |app| {
        app.key("cmd+a");
        app.key("shift+delete");
    });
    assert!(
        nothing_left
            .unwrap_err()
            .contains("leave nothing in the sequence")
    );
}

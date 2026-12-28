use std::sync::Arc;

use serde_json::{Value, json};
use uncut_model::{JsonField as _, Project};

use super::*;

const SECOND: f64 = 30.0;

fn media(id: &str, kind: &str, seconds: f64) -> Value {
    json!({ "id": id, "kind": kind, "name": id, "path": id,
        "probe": { "frames": seconds * SECOND, "hasAudio": true, "width": 1920, "height": 1080 } })
}

/// Two takes of a camera and one of a second camera, one after the other on Main with their
/// sounds on A1, and a microphone that ran all the time on A2.
fn desk() -> Desk {
    let clip = |id: &str, media: &str, from: f64, seconds: f64| {
        json!({ "id": id, "type": "clip", "media": media, "in": from * SECOND, "mute": true,
            "duration": seconds * SECOND, "link": id })
    };
    let sound = |id: &str, media: &str, from: f64, start: f64, seconds: f64| {
        json!({ "id": format!("{id}-sound"), "type": "audio", "media": media,
            "in": from * SECOND, "start": start * SECOND, "duration": seconds * SECOND, "link": id })
    };
    let project = json!({
        "format": "uncut/0", "name": "Talk",
        "canvas": { "width": 1920, "height": 1080, "fps": SECOND },
        "media": [media("cam", "video", 60.0), media("cam-2", "video", 60.0),
            media("wide", "video", 200.0), media("mic", "audio", 3600.0)],
        "tracks": [
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                clip("one", "cam", 5.0, 50.0), clip("wide", "wide", 0.0, 200.0),
                clip("two", "cam-2", 0.0, 60.0)] },
            { "id": "a1", "kind": "audio", "name": "Audio", "items": [
                sound("one", "cam", 5.0, 0.0, 50.0), sound("wide", "wide", 0.0, 50.0, 200.0),
                sound("two", "cam-2", 0.0, 250.0, 60.0)] },
            { "id": "a2", "kind": "audio", "name": "Audio 2", "items": [
                { "id": "mic", "type": "audio", "media": "mic", "start": 0, "duration": 3600.0 * SECOND }] },
        ],
    });
    Desk::new(Arc::new(Project::from_value(project).unwrap()))
}

fn ids(items: &[&str]) -> Vec<Id> {
    items.iter().map(ToString::to_string).collect()
}

fn later(seconds: f64) -> SameSound {
    SameSound {
        offset: seconds,
        pace: 0.0,
    }
}

fn after(desk: &Desk, plan: &Plan) -> Desk {
    Desk::new(desk.draft(&plan.ops).unwrap())
}

/// Track, start and in point, in seconds.
fn place(desk: &Desk, item: &str) -> (String, f64, f64) {
    let spot = desk.find(item).unwrap();
    let from = spot.item.in_frame.unwrap_or(0.0);
    (spot.track.name.clone(), spot.start / SECOND, from / SECOND)
}

fn at(track: &str, start: f64, from: f64) -> (String, f64, f64) {
    (track.to_owned(), start, from)
}

#[test]
fn everything_goes_to_where_its_sound_is_and_nothing_is_lost() {
    let desk = desk();
    let items = ids(&["one", "wide", "two", "mic"]);
    assert_eq!(desk.sounds_to_hear(&items).unwrap()[0], "cam");
    // The microphone began 30 s before the first take, the second camera 10 s after it, and the
    // second take 100 s after it.
    let heard = HashMap::from([
        ("mic".to_owned(), later(-30.0)),
        ("wide".to_owned(), later(10.0)),
        ("cam-2".to_owned(), later(100.0)),
    ]);
    let lined_up = desk.line_up(&items, &heard).unwrap();
    let now = after(&desk, &lined_up.plan);
    assert_eq!(place(&now, "one"), at("Main", 0.0, 5.0));
    assert_eq!(place(&now, "one-sound"), at("Audio", 0.0, 5.0));
    assert_eq!(place(&now, "mic"), at("Audio 2", 0.0, 35.0));
    assert_eq!(place(&now, "wide"), at("Video", 5.0, 0.0));
    assert_eq!(place(&now, "wide-sound"), at("Audio 3", 5.0, 0.0));
    assert_eq!(place(&now, "two"), at("Main", 95.0, 0.0));
    assert_eq!(place(&now, "two-sound"), at("Audio", 95.0, 0.0));
    let note = lined_up.note.unwrap();
    assert!(
        note.starts_with("3 recordings are lined up with cam."),
        "{note}"
    );
    assert!(note.contains("What mic heard before the timeline starts was cut off."));

    let again = now.line_up(&items, &heard).unwrap();
    assert!(again.plan.is_empty(), "{:?}", again.plan.ops);
}

#[test]
fn an_unsure_match_moves_nothing() {
    let desk = desk();
    let refused = desk.line_up(&ids(&["one", "mic"]), &HashMap::new());
    let why = "These two don't share a sound, so nothing was moved.";
    assert_eq!(refused.unwrap_err(), why);
    let heard = HashMap::from([("mic".to_owned(), later(0.0))]);
    let some = desk.line_up(&ids(&["one", "wide", "mic"]), &heard).unwrap();
    assert!(
        some.note
            .unwrap()
            .contains("wide doesn't share a sound with them, so it stayed.")
    );
    assert_eq!(
        place(&after(&desk, &some.plan), "wide"),
        at("Main", 50.0, 0.0)
    );
}

#[test]
fn a_clock_that_runs_slow_is_made_up_for_until_the_end() {
    let desk = desk();
    let pace = 1.0 / 3600.0;
    let heard = HashMap::from([("mic".to_owned(), SameSound { offset: 20.0, pace })]);
    let lined_up = desk.line_up(&ids(&["one", "mic"]), &heard).unwrap();
    let now = after(&desk, &lined_up.plan);
    let mic = now.find("mic").unwrap();
    assert_eq!(mic.start, 15.0 * SECOND);
    let last = mic.item.source_frames(mic.item.duration) / SECOND;
    let heard_at = mic.end() / SECOND + 5.0;
    assert!((last - 3600.0).abs() < 0.04, "{last}");
    assert!(
        (heard_at - heard["mic"].at(last)).abs() < 0.04,
        "{heard_at}"
    );
    let note = lined_up.note.unwrap();
    assert!(
        note.contains("lost 1.00 s in 60 min, so its speed was adjusted."),
        "{note}"
    );
}

#[test]
fn the_good_sound_is_cut_with_the_picture() {
    let desk = desk();
    let items = ids(&["one", "mic"]);
    let heard = HashMap::from([("mic".to_owned(), later(-30.0))]);
    let names: Vec<_> = desk
        .sounds_to_use(&items)
        .into_iter()
        .map(|sound| (sound.item, sound.is_used))
        .collect();
    assert_eq!(
        names,
        [("mic".to_owned(), false), ("one".to_owned(), false)]
    );
    let used = desk.line_up_and_use(&items, &heard, Some("mic")).unwrap();
    let now = after(&desk, &used.plan);
    let is_muted = |item: &str| now.find(item).unwrap().item.mute == Some(true);
    assert_eq!(
        ["one", "one-sound", "mic"].map(is_muted),
        [true, true, false]
    );
    let mates: Vec<_> = now.mates("one").map(|mate| mate.item.id.clone()).collect();
    assert_eq!(mates, ["one-sound", "mic"]);

    let back = after(
        &now,
        &now.use_sound_of(&ids(&["one", "wide"]), "one").unwrap(),
    );
    assert_eq!(back.find("one-sound").unwrap().item.mute, None);
}

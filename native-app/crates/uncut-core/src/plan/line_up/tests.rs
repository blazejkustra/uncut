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

/// How these go with the camera.
fn heard(others: &[(&str, SameSound)]) -> SameSounds {
    let mut heard = SameSounds::default();
    for (media, same) in others
        .iter()
        .copied()
        .chain([("cam", SameSound::default())])
    {
        heard.add(media.to_owned(), "cam".to_owned(), same);
    }
    heard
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
fn every_recording_goes_along_with_the_takes_on_main() {
    let desk = desk();
    let items = ids(&["one", "wide", "two", "mic"]);
    assert_eq!(desk.sounds_to_hear(&items).unwrap()[0], "cam");
    // The microphone began 30 s before the first take, the second camera 10 s after it, and the
    // second take 100 s after it.
    let heard = heard(&[
        ("mic", later(-30.0)),
        ("wide", later(10.0)),
        ("cam-2", later(100.0)),
    ]);
    let lined_up = desk.line_up(&items, &heard).unwrap();
    let now = after(&desk, &lined_up.plan);
    assert_eq!(place(&now, "one"), at("Main", 0.0, 5.0));
    assert_eq!(place(&now, "one-sound"), at("Audio", 0.0, 5.0));
    assert_eq!(place(&now, "mic"), at("Audio 2", 0.0, 35.0));
    assert_eq!(place(&now, "wide"), at("Video", 5.0, 0.0));
    assert_eq!(place(&now, "wide-sound"), at("Audio 3", 5.0, 0.0));
    assert_eq!(place(&now, "two"), at("Main", 50.0, 0.0));
    assert_eq!(place(&now, "mic-1"), at("Audio 2", 50.0, 130.0));
    assert_eq!(place(&now, "wide-1"), at("Video", 50.0, 90.0));
    let mates: Vec<_> = now.mates("two").map(|mate| &*mate.item.id).collect();
    assert_eq!(mates, ["wide-1", "wide-sound-1", "two-sound", "mic-1"]);
    let last = now.spots().map(|spot| spot.end()).fold(0.0, f64::max);
    assert_eq!(last, 110.0 * SECOND);
    assert_eq!(
        lined_up.note.unwrap(),
        "2 recordings are lined up with cam and cam-2. What they recorded besides was cut off."
    );

    let again = now.line_up(&items, &heard).unwrap();
    assert!(again.plan.is_empty(), "{:?}", again.plan.ops);
}

#[test]
fn an_unsure_match_moves_nothing() {
    let desk = desk();
    let refused = desk.line_up(&ids(&["one", "mic"]), &SameSounds::default());
    let why = "These two don't share a sound, so nothing was moved.";
    assert_eq!(refused.unwrap_err(), why);
    let heard = heard(&[("mic", later(0.0))]);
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
fn sounds_alone_are_shifted_whole_and_a_slow_clock_is_made_up_for() {
    let mut project = desk().project().to_value();
    project["tracks"][0]["items"] = json!([]);
    project["tracks"][1]["items"] = json!([{ "id": "phone", "type": "audio", "media": "cam",
        "start": 0, "duration": 60.0 * SECOND }]);
    project["tracks"][2]["items"][0]["start"] = json!(10.0 * SECOND);
    let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
    let pace = 1.0 / 3600.0;
    let same = SameSound { offset: 20.0, pace };
    let items = ids(&["phone", "mic"]);
    let lined_up = desk.line_up(&items, &heard(&[("mic", same)])).unwrap();
    let now = after(&desk, &lined_up.plan);
    let (mic, phone) = (now.find("mic").unwrap(), now.find("phone").unwrap());
    assert_eq!((mic.start, phone.start), (20.0 * SECOND, 0.0));
    let last = mic.item.source_frames(mic.item.duration) / SECOND;
    assert!((last - 3600.0).abs() < 0.04, "{last}");
    assert!((mic.end() / SECOND - same.at(last)).abs() < 0.04);
    assert_eq!(
        lined_up.note.unwrap(),
        "mic is lined up with cam. The clock that recorded mic loses 0.17 s in 10 min, so its speed was adjusted."
    );
}

#[test]
fn the_good_sound_is_cut_with_the_picture() {
    let desk = desk();
    let items = ids(&["one", "mic"]);
    let heard = heard(&[("mic", later(-30.0))]);
    assert!(desk.sounds_to_use(&items).is_empty());
    let lined_up = desk.line_up(&items, &heard).unwrap();
    let sounds = after(&desk, &lined_up.plan).sounds_to_use(&items);
    let names: Vec<_> = sounds.iter().map(|it| (&*it.name, it.is_used)).collect();
    assert_eq!(names, [("mic", false), ("cam", false)]);
    let used = desk.line_up_and_use(&items, &heard, Some("mic")).unwrap();
    let now = after(&desk, &used.plan);
    let is_muted = |item: &str| now.find(item).unwrap().item.mute == Some(true);
    assert_eq!(
        ["one", "one-sound", "mic"].map(is_muted),
        [true, true, false]
    );
    let mates: Vec<_> = now.mates("one").map(|mate| mate.item.id.clone()).collect();
    assert_eq!(mates, ["one-sound", "mic"]);

    let back = now.use_sound_of(&ids(&["one", "wide"]), "one").unwrap();
    let back = after(&now, &back.plan);
    assert_eq!(back.find("one-sound").unwrap().item.mute, None);
}

/// The desk with these pieces of the microphone (start and end) under the first take only.
fn with_pieces(pieces: &[(f64, f64)]) -> Desk {
    let mut project = desk().project().to_value();
    let piece = |(at, (start, end)): (usize, &(f64, f64))| {
        json!({ "id": format!("mic-{at}"), "type": "audio", "media": "mic", "start": start,
            "in": start, "duration": end - start, "link": "one" })
    };
    let pieces: Vec<Value> = pieces.iter().enumerate().map(piece).collect();
    project["tracks"][2]["items"] = json!(pieces);
    Desk::new(Arc::new(Project::from_value(project).unwrap()))
}

/// Start, end and fades of what is heard on a track.
fn heard_on(desk: &Desk, track: usize) -> Vec<[f64; 4]> {
    let project = desk.project().to_value();
    let items = project["tracks"][track]["items"].as_array().unwrap().iter();
    let number = |item: &Value, name: &str| item[name].as_f64().unwrap_or(0.0);
    let heard = items.filter(|item| item["mute"] != true && number(item, "start") < 1500.0);
    let place = |item: &Value| {
        let start = number(item, "start");
        let fades = (number(item, "fadeIn"), number(item, "fadeOut"));
        [start, start + number(item, "duration"), fades.0, fades.1]
    };
    heard.map(place).collect()
}

#[test]
fn the_camera_is_heard_where_the_good_sound_has_nothing() {
    let desk = with_pieces(&[(100.0, 500.0), (503.0, 700.0), (900.0, 1400.0)]);
    let items = ids(&["one", "mic-0", "mic-1", "mic-2"]);
    let used = desk.use_sound_of(&items, "mic-0").unwrap();
    assert_eq!(
        used.note.unwrap(),
        "The film uses the sound of mic. The sound of cam stays at the start, in the gaps and at the end."
    );
    let now = after(&desk, &used.plan);
    let camera = [
        [0.0, 101.0, 0.0, 1.0],
        [699.0, 901.0, 1.0, 1.0],
        [1399.0, 1500.0, 1.0, 0.0],
    ];
    assert_eq!(heard_on(&now, 1), camera);
    let mic = [
        [100.0, 500.0, 1.0, 0.0],
        [503.0, 700.0, 0.0, 1.0],
        [900.0, 1400.0, 1.0, 1.0],
    ];
    assert_eq!(heard_on(&now, 2), mic);
    assert_eq!(now.find("one").unwrap().item.duration, 1500.0);
    let again = now.use_sound_of(&items, "mic-0");
    let why = "mic is the only one that is heard already.";
    assert_eq!(again.unwrap_err(), why);

    let back = now.use_sound_of(&items, "one").unwrap();
    let back = after(&now, &back.plan);
    assert!(heard_on(&back, 2).is_empty());
    let whole = heard_on(&back, 1);
    assert_eq!((whole[0][0], whole.last().unwrap()[1]), (0.0, 1500.0));
    assert!(whole.iter().all(|it| it[2..] == [0.0, 0.0]), "{whole:?}");
    let again = back.use_sound_of(&items, "mic-0").unwrap();
    assert_eq!(heard_on(&after(&back, &again.plan), 1), camera);
}

#[test]
fn a_few_frames_without_the_good_sound_make_no_slivers() {
    let desk = with_pieces(&[(4.0, 1496.0)]);
    let used = desk.use_sound_of(&ids(&["one", "mic-0"]), "mic-0").unwrap();
    assert_eq!(used.note.unwrap(), "The film uses the sound of mic.");
    let now = after(&desk, &used.plan);
    assert!(heard_on(&now, 1).is_empty());
    assert_eq!(heard_on(&now, 2), [[4.0, 1496.0, 0.0, 0.0]]);
}

#[test]
fn a_sound_inside_the_clip_goes_beside_it_and_the_picture_stays_whole() {
    let mut project = with_pieces(&[(300.0, 1500.0)]).project().to_value();
    project["tracks"][1]["items"] = json!([]);
    let clip = project["tracks"][0]["items"][0].as_object_mut().unwrap();
    clip.remove("mute");
    let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
    let used = desk.use_sound_of(&ids(&["one", "mic-0"]), "mic-0").unwrap();
    let now = after(&desk, &used.plan);
    let clip = now.find("one").unwrap().item;
    assert_eq!((clip.duration, clip.mute), (1500.0, Some(true)));
    assert_eq!(heard_on(&now, 1), [[0.0, 301.0, 0.0, 1.0]]);
}

//! A camera in pieces: the good sound is right under each of them, whatever comes first.

use std::sync::Arc;

use serde_json::json;
use uncut_model::{DeleteItem, JsonField as _, MoveItem, Op, Project};

use super::*;
use crate::captions::CaptionsRequest;
use crate::transcript::{CutWords, Speech, TextCutRequest, Transcript, Transcripts, words_on_main};

const FPS: f64 = 30.0;
/// The microphone was switched on so many seconds after the camera.
const LATER: f64 = 5.0;

/// In point, length and speed of a piece of the camera, one after the other on Main.
type Shown = (f64, f64, f64);

fn film(pieces: &[Shown], mic: (f64, f64)) -> Desk {
    let media = |id: &str, kind: &str, frames: f64| {
        json!({ "id": id, "kind": kind, "name": id, "path": id,
            "probe": { "frames": frames, "hasAudio": true, "width": 1920, "height": 1080 } })
    };
    let mut start = 0.0;
    let (mut clips, mut sounds) = (Vec::new(), Vec::new());
    for (at, (from, duration, speed)) in pieces.iter().enumerate() {
        let id = format!("piece-{at}");
        clips.push(
            json!({ "id": id, "type": "clip", "media": "cam", "in": from,
            "duration": duration, "speed": speed, "mute": true, "link": id }),
        );
        sounds.push(
            json!({ "id": format!("{id}-sound"), "type": "audio", "media": "cam",
            "in": from, "start": start, "duration": duration, "speed": speed, "link": id }),
        );
        start += duration;
    }
    let mic = json!({ "id": "mic", "type": "audio", "media": "mic", "start": mic.0,
        "duration": mic.1 });
    let project = json!({
        "format": "uncut/0", "name": "Talk",
        "canvas": { "width": 1920, "height": 1080, "fps": FPS },
        "media": [media("cam", "video", 3000.0), media("mic", "audio", 2400.0)],
        "tracks": [
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": clips },
            { "id": "a1", "kind": "audio", "name": "Audio", "items": sounds },
            { "id": "a2", "kind": "audio", "name": "Audio 2", "items": [mic] },
        ],
    });
    Desk::new(Arc::new(Project::from_value(project).unwrap()))
}

fn heard(pace: f64) -> SameSounds {
    let offset = LATER;
    let mut heard = SameSounds::default();
    heard.add(
        "mic".to_owned(),
        "cam".to_owned(),
        SameSound { offset, pace },
    );
    heard.add("cam".to_owned(), "cam".to_owned(), SameSound::default());
    heard
}

fn ids(items: &[&str]) -> Vec<Id> {
    items.iter().map(ToString::to_string).collect()
}

fn after(desk: &Desk, ops: &[Op]) -> Desk {
    Desk::new(desk.draft(ops).unwrap())
}

fn playing<'a>(desk: &'a Desk, media: &str, frame: f64) -> Vec<Spot<'a>> {
    let plays = |spot: &Spot| {
        spot.item.media.as_deref() == Some(media)
            && spot.start <= frame
            && frame < spot.end()
            && spot.item.mute != Some(true)
    };
    desk.spots().filter(plays).collect()
}

fn source_at(spot: &Spot, frame: f64) -> f64 {
    let local = frame - spot.start;
    spot.item.in_frame.unwrap_or(0.0) + spot.item.source_frames(local)
}

/// Nothing but the words of the picture is heard, and always something: the microphone where it
/// ran, else the camera.
fn assert_in_sync(desk: &Desk, pace: f64) {
    let main = desk.main_lane().unwrap();
    let end = desk
        .spots_on(main)
        .map(|spot| spot.end())
        .fold(0.0, f64::max);
    for piece in desk.spots_on(main) {
        let mut frame = piece.start + 3.0;
        while frame < piece.end() - 3.0 {
            let shown = source_at(&piece, frame);
            let recorded = (shown - LATER * FPS) / (1.0 + pace);
            let good = playing(desk, "mic", frame);
            let camera = playing(desk, "cam", frame);
            if (3.0..2397.0).contains(&recorded) {
                let [good] = good[..] else {
                    panic!("{} microphones at {frame}", good.len());
                };
                let off = source_at(&good, frame) - recorded;
                assert!(off.abs() <= 1.5, "{off} frames off at {frame}");
                assert!(camera.is_empty(), "both are heard at {frame}");
                assert_eq!(good.item.link, piece.item.link, "at {frame}");
            } else if recorded < -3.0 || recorded > 2403.0 {
                assert!(good.is_empty(), "the microphone at {frame}");
                assert_eq!(camera.len(), 1, "the camera at {frame}");
                assert!((source_at(&camera[0], frame) - shown).abs() <= 1.0);
                assert_eq!(camera[0].item.link, piece.item.link, "at {frame}");
            }
            frame += 7.0;
        }
    }
    let sounds = desk.spots().filter(|spot| !spot.is_main());
    let last = sounds.map(|spot| spot.end()).fold(0.0, f64::max);
    assert!(last <= end, "sounds until {last}, pictures until {end}");
}

fn used(desk: &Desk, items: &[&str], pace: f64) -> (Desk, String) {
    let plan = desk.line_up_and_use(&ids(items), &heard(pace), Some("mic"));
    let plan = plan.unwrap();
    (after(desk, &plan.plan.ops), plan.note.unwrap())
}

const EDITED: [Shown; 4] = [
    (100.0, 400.0, 1.0),
    (700.0, 300.0, 1.0),
    (1500.0, 600.0, 1.0),
    (2650.0, 300.0, 1.0),
];

#[test]
fn the_good_sound_is_cut_like_a_camera_that_was_cut_first() {
    let desk = film(&EDITED, (0.0, 2400.0));
    let (now, note) = used(&desk, &["piece-0", "mic"], 0.0);
    assert_eq!(
        note,
        "mic is lined up with the 4 pieces of cam. \
         What it recorded besides was cut off. The film uses the sound of mic. \
         The sound of cam stays at the start and the end."
    );
    assert_in_sync(&now, 0.0);
    let again = now.use_sound_of(&ids(&["piece-2", "mic"]), "mic");
    assert_eq!(
        again.unwrap_err(),
        "mic is the only one that is heard already."
    );
    let lines = now.heard_with_pieces(&ids(&["piece-1", "mic"]));
    assert_eq!(
        lines[1],
        "piece-1 at 0:13.3 to 0:23.3: mic from 0:18.3 of its file (0:13.3 to 0:23.3)."
    );
}

#[test]
fn lining_up_alone_is_right_for_every_piece_and_repairs_what_was_shifted() {
    let shifted = film(&EDITED, (50.0, 2400.0));
    let items = ids(&["piece-0", "mic"]);
    assert!(shifted.is_out_of_line(&items, "mic"));
    let plan = shifted.line_up(&items, &heard(0.0)).unwrap();
    assert_eq!(
        plan.note.unwrap(),
        "mic is lined up with the 4 pieces of cam. What it recorded besides was cut off."
    );
    let now = after(&shifted, &plan.plan.ops);
    let again = now.line_up(&items, &heard(0.0)).unwrap();
    assert!(again.plan.is_empty(), "{:?}", again.plan.ops);
    assert!(again.note.unwrap().contains("the 4 pieces of cam already."));
    assert!(!now.is_out_of_line(&items, "mic"));
    let plan = now.use_sound_of(&items, "mic").unwrap();
    assert_in_sync(&after(&now, &plan.plan.ops), 0.0);
}

#[test]
fn every_later_edit_takes_the_good_sound_along() {
    let whole = [
        (0.0, 900.0, 1.0),
        (900.0, 800.0, 1.0),
        (1700.0, 1300.0, 1.0),
    ];
    let desk = film(&whole, (400.0, 2400.0));
    let (now, _) = used(&desk, &["piece-0", "mic"], 0.0);
    assert_in_sync(&now, 0.0);
    let good = |desk: &Desk| {
        let spots = desk
            .spots()
            .filter(|spot| spot.item.media.as_deref() == Some("mic"));
        let mut places: Vec<_> = spots.map(|spot| (spot.start, spot.end())).collect();
        places.sort_by(|one, other| one.0.total_cmp(&other.0));
        places
    };
    assert_eq!(
        good(&now),
        [(150.0, 900.0), (900.0, 1700.0), (1700.0, 2550.0)]
    );

    let delete = |item: &str| DeleteItem::new(item.to_owned()).into();
    assert_in_sync(&after(&now, &[delete("piece-1")]), 0.0);
    assert_in_sync(&after(&now, &[delete("piece-0")]), 0.0);
    let cut = now.split(&ids(&["piece-2"]), 2000.0).unwrap();
    let cut = after(&now, &cut.plan.ops);
    assert_in_sync(&cut, 0.0);
    let first = MoveItem {
        index: Some(0.0),
        ..MoveItem::new("piece-2".to_owned())
    };
    let moved = after(&cut, &[delete("piece-1"), first.into()]);
    assert_in_sync(&moved, 0.0);
    let again = moved
        .line_up(&ids(&["piece-0", "mic"]), &heard(0.0))
        .unwrap();
    assert!(again.plan.is_empty(), "{:?}", again.plan.ops);
}

#[test]
fn a_shorter_good_sound_closes_up_as_far_as_its_picture() {
    let pieces = [
        (19.0, 400.0, 1.0),
        (719.0, 500.0, 1.0),
        (1519.0, 800.0, 1.0),
    ];
    let (now, _) = used(&film(&pieces, (0.0, 2400.0)), &["piece-0", "mic"], 0.0);
    let starts = |desk: &Desk, media: &str| {
        let plays = |spot: &Spot| spot.item.media.as_deref() == Some(media) && !spot.is_main();
        let mut starts: Vec<_> = desk.spots().filter(plays).map(|spot| spot.start).collect();
        starts.sort_by(f64::total_cmp);
        starts
    };
    assert_eq!(starts(&now, "mic"), [131.0, 400.0, 900.0]);
    let plan = now.delete_closing_up(&now.with_mates("piece-0")).unwrap();
    assert_eq!(starts(&after(&now, &plan.ops), "mic"), [0.0, 500.0]);
}

#[test]
fn pieces_in_another_order_at_another_speed_and_shown_twice_get_their_own_part() {
    let pieces = [
        (2000.0, 300.0, 1.0),
        (600.0, 200.0, 2.0),
        (300.0, 250.0, 0.5),
        (2100.0, 200.0, 1.0),
    ];
    let desk = film(&pieces, (0.0, 2400.0));
    let (now, _) = used(&desk, &["piece-0", "mic"], 0.0);
    assert_in_sync(&now, 0.0);
    let again = now.line_up(&ids(&["piece-0", "mic"]), &heard(0.0)).unwrap();
    assert!(again.plan.is_empty(), "{:?}", again.plan.ops);
}

#[test]
fn a_clock_that_runs_fast_is_made_up_for_in_every_piece() {
    let pace = 1.0 / 600.0;
    let pieces = [
        (200.0, 1200.0, 1.0),
        (1400.0, 300.0, 1.0),
        (1900.0, 300.0, 1.0),
    ];
    let (now, _) = used(&film(&pieces, (0.0, 2400.0)), &["piece-0", "mic"], pace);
    assert_in_sync(&now, pace);
    let again = now
        .line_up(&ids(&["piece-0", "mic"]), &heard(pace))
        .unwrap();
    assert!(again.plan.is_empty(), "{:?}", again.plan.ops);
}

#[test]
fn a_piece_that_plays_backwards_keeps_its_sound_and_is_named() {
    let mut project = film(&EDITED, (0.0, 2400.0)).project().to_value();
    for track in [0, 1] {
        project["tracks"][track]["items"][1]["reverse"] = json!(true);
    }
    let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
    let (now, note) = used(&desk, &["piece-0", "mic"], 0.0);
    assert!(
        note.contains(
            "cam plays backwards, in a loop or at a changing speed from 0:13.3 to 0:23.3"
        ),
        "{note}"
    );
    assert!(playing(&now, "mic", 550.0).is_empty());
    assert_eq!(playing(&now, "cam", 550.0).len(), 1);
}

#[test]
fn music_and_a_picture_without_a_sound_stay_out_of_it() {
    let mut project = film(&EDITED, (0.0, 2400.0)).project().to_value();
    let media = project["media"].as_array_mut().unwrap();
    media.push(
        json!({ "id": "song", "kind": "audio", "name": "song", "path": "song",
        "probe": { "frames": 4000, "hasAudio": true } }),
    );
    media.push(
        json!({ "id": "coast", "kind": "video", "name": "coast", "path": "coast",
        "probe": { "frames": 900, "hasAudio": false, "width": 1920, "height": 1080 } }),
    );
    let tracks = project["tracks"].as_array_mut().unwrap();
    tracks.push(
        json!({ "id": "a3", "kind": "audio", "name": "Audio 3", "items": [
        { "id": "song", "type": "audio", "media": "song", "start": 0, "duration": 1600 }] }),
    );
    tracks.insert(
        0,
        json!({ "id": "v2", "kind": "video", "name": "Video", "items": [
        { "id": "coast", "type": "clip", "media": "coast", "start": 200, "duration": 300 }] }),
    );
    let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
    let all: Vec<Id> = desk.spots().map(|spot| spot.item.id.clone()).collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let (now, note) = used(&desk, &all, 0.0);
    assert!(
        note.contains("song doesn't share a sound with them, so it stayed. coast has no sound, so it was left out."),
        "{note}"
    );
    for item in ["song", "coast"] {
        assert_eq!(now.find(item).unwrap().item, desk.find(item).unwrap().item);
    }
    let offered = now.sounds_to_use(&ids(&all));
    let offered: Vec<_> = offered.iter().map(|sound| &*sound.name).collect();
    assert_eq!(offered, ["mic", "cam"]);
}

/// A word every second of the microphone, half a second long, with a pause after each.
fn said() -> Speech {
    let words = (0..80).map(|at| {
        let at = f64::from(at);
        json!({ "text": format!("word-{at}"), "start": at + 0.2, "end": at + 0.7, "q": 3 })
    });
    let words: Vec<_> = words.collect();
    let found = json!({ "hasAudio": true, "language": "en", "seconds": 80, "words": words });
    Speech::of(Transcript::from_analysis(&found).unwrap())
}

#[test]
fn words_of_the_good_sound_are_cut_out_of_everything_and_the_captions_follow() {
    // The microphone has a hole in the first piece and begins later than the camera.
    let desk = film(&[(0.0, 1500.0, 1.0), (1800.0, 900.0, 1.0)], (150.0, 2400.0));
    let hole = desk.split(&ids(&["mic"]), 600.0).unwrap();
    let hole = after(&desk, &hole.plan.ops);
    let second = hole.spots().find(|spot| spot.start == 600.0).unwrap();
    let second = second.item.id.clone();
    let split = hole.split(std::slice::from_ref(&second), 700.0).unwrap();
    let hole = after(&hole, &split.plan.ops);
    let desk = after(&hole, &[DeleteItem::new(second).into()]);
    let (now, _) = used(&desk, &["piece-0", "mic"], 0.0);

    let speech = said();
    let captions = CaptionsRequest::new("mic".to_owned());
    let made = now.make_captions(&speech, &captions).unwrap();
    let now = after(&now, &made.plan.ops);
    let words = |desk: &Desk| {
        let transcripts = Transcripts::from([("mic", &speech.transcript.words[..])]);
        let project = Arc::clone(desk.project());
        let heard = words_on_main(&project, &transcripts);
        heard
            .iter()
            .map(|word| (word.index, word.from))
            .collect::<Vec<_>>()
    };
    let before = words(&now);
    assert_eq!(before[0], (0, 156.0), "{before:?}");
    let cut = TextCutRequest {
        words: [(3.0, 5.0), (25.0, 27.0), (60.0, 61.0)]
            .map(|(from, to)| CutWords {
                from,
                to,
                clip: None,
            })
            .to_vec(),
        by_hand: true,
        ..TextCutRequest::default()
    };
    let cut = now.cut_text("mic", &speech, &cut).unwrap();
    let after = after(&now, &cut.plan.ops);
    let left = words(&after);
    let gone = [3, 4, 5, 25, 26, 27, 60, 61];
    let expected = before
        .iter()
        .map(|word| word.0)
        .filter(|word| !gone.contains(word));
    let expected: Vec<_> = expected.collect();
    assert_eq!(left.iter().map(|word| word.0).collect::<Vec<_>>(), expected);
    let mut both = 0;
    for piece in after.spots().filter(|spot| spot.is_main()) {
        let mut frame = piece.start + 2.0;
        while frame < piece.end() - 2.0 {
            let shown = source_at(&piece, frame);
            let (good, camera) = (playing(&after, "mic", frame), playing(&after, "cam", frame));
            assert!(
                good.len() + camera.len() >= 1,
                "nothing is heard at {frame}"
            );
            both += good.len().min(camera.len());
            for good in good {
                assert_eq!(source_at(&good, frame), shown - LATER * FPS, "{frame}");
            }
            for camera in camera {
                assert_eq!(source_at(&camera, frame), shown, "{frame}");
            }
            frame += 1.0;
        }
    }
    assert_eq!(both, 4, "one sound goes over into the other in a frame");
}

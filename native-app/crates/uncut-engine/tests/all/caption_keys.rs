//! Keys on captions, seen in the pictures that the viewer and an export draw.

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_core::Timeline;
use uncut_core::captions::CaptionsRequest;
use uncut_core::plan::Desk;
use uncut_core::transcript::{Speech, Transcript};
use uncut_engine::test_support::Shelf;
use uncut_engine::{Grabber, Platform};
use uncut_media::test_support::tools;
use uncut_model::{Edge, JsonField, Op, Project};

const SIZE: (u32, u32) = (640, 360);
const BRIGHT: u8 = 40;

/// "MM" twice a second for four seconds, each on a card of its own.
fn words() -> Value {
    let word = |half: u32| {
        let start = f64::from(half) / 2.0;
        json!({ "text": "MM", "start": start, "end": start + 0.5 })
    };
    (0..8).map(word).collect()
}

fn keyed_captions() -> Desk {
    let project = json!({
        "format": "uncut/0", "name": "Keys", "textLooks": 1,
        "canvas": { "width": SIZE.0, "height": SIZE.1, "fps": 30 },
        "media": [{ "id": "voice", "kind": "audio", "name": "voice", "path": "voice",
            "probe": { "frames": 120, "fps": 30, "hasAudio": true } }],
        "tracks": [
            { "id": "titles", "kind": "text", "name": "Captions", "items": [
                { "id": "said", "type": "captions", "source": "voice", "start": 0, "duration": 120,
                  "coversMain": true, "anyTrack": true, "mode": "line", "lines": { "maxWords": 1, "maxLines": 1 },
                  "transform": { "x": 20, "y": 40, "w": 300 },
                  "style": { "preset": "text.caption", "size": 40, "color": "#ffffff" },
                  "words": words(),
                  "keys": [
                      { "frame": 30, "x": 20, "y": 40, "opacity": 1 },
                      { "frame": 60, "x": 220, "y": 240, "opacity": 1 },
                      { "frame": 90, "opacity": 0 },
                  ] },
            ] },
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] },
            { "id": "sound", "kind": "audio", "name": "Sound", "items": [
                { "id": "talk", "type": "audio", "media": "voice", "start": 0, "in": 0,
                  "duration": 120 },
            ] },
        ],
    });
    Desk::new(Arc::new(Project::from_value(project).unwrap()))
}

fn after(desk: &Desk, ops: &[Op]) -> Desk {
    Desk::new(desk.draft(ops).unwrap())
}

/// The left and the top of the letters, and how bright they get. None without letters.
type Seen = Option<(u32, u32, u8)>;

fn seen(grabber: &mut Grabber, desk: &Desk, frames: &[u32]) -> Vec<Seen> {
    let timeline = Arc::new(Timeline::new(desk.project()));
    let look = |frame: &u32| {
        let picture = grabber.grab(&timeline, f64::from(*frame), SIZE).unwrap();
        let greens = picture.rgba.iter().skip(1).step_by(4);
        let bright = (0_u32..).zip(greens).filter(|(_, green)| **green > BRIGHT);
        let places = bright.map(|(at, green)| (at % SIZE.0, at / SIZE.0, *green));
        places.reduce(|one, next| (one.0.min(next.0), one.1.min(next.1), one.2.max(next.2)))
    };
    frames.iter().map(look).collect()
}

fn assert_alike(got: &[Seen], wanted: &[Seen], when: &str) {
    for (got, wanted) in got.iter().zip(wanted) {
        let is_alike = match (got, wanted) {
            (Some(one), Some(other)) => {
                one.0.abs_diff(other.0) <= 1
                    && one.1.abs_diff(other.1) <= 1
                    && one.2.abs_diff(other.2) <= 3
            }
            (one, other) => one == other,
        };
        assert!(is_alike, "{when}: {got:?} for {wanted:?}");
    }
}

#[test]
fn keys_move_and_fade_captions_through_trims_splits_and_a_remake() {
    let platform = Platform::portable(tools()).expect("a GPU");
    let shelf = Shelf::of_the_media_set();
    let mut grabber = Grabber::new(platform, shelf).expect("a grabber");
    let desk = keyed_captions();
    let frames = [31, 46, 62, 76, 100];
    let whole = seen(&mut grabber, &desk, &frames);
    let before = seen(&mut grabber, &desk, &[5])[0].expect("letters");
    let at = |index: usize| whole[index].expect("letters");
    let moved = (at(2).0 - before.0, at(2).1 - before.1);
    assert!((195..=205).contains(&moved.0) && (195..=205).contains(&moved.1));
    let half = (at(1).0 - before.0, at(1).1 - before.1);
    assert!((100..=112).contains(&half.0) && (100..=112).contains(&half.1));
    assert!(at(0).2 > 250 && (100..160).contains(&at(3).2), "{whole:?}");
    assert_eq!(whole[4], None);

    let captions = "said".to_owned();
    let trim = desk.trim(&captions, Edge::Start, 15.0, None).unwrap();
    let trimmed = after(&desk, &trim.plan.ops);
    assert_alike(&seen(&mut grabber, &trimmed, &frames), &whole, "trimmed");
    assert_eq!(seen(&mut grabber, &trimmed, &[5]), [None]);

    let split = trimmed.split(&[captions], 45.0).unwrap();
    let halved = after(&trimmed, &split.plan.ops);
    assert_alike(&seen(&mut grabber, &halved, &frames), &whole, "split");

    let found = json!({ "hasAudio": true, "language": "en", "seconds": 4, "words": words() });
    let speech = Speech::of(Transcript::from_analysis(&found).unwrap());
    let request = CaptionsRequest::new("voice".to_owned());
    let remade = halved.make_captions(&speech, &request).unwrap();
    let joined = after(&halved, &remade.plan.ops);
    assert_eq!(joined.project().tracks[0].items.len(), 1);
    assert_alike(&seen(&mut grabber, &joined, &frames), &whole, "remade");
    assert_eq!(seen(&mut grabber, &joined, &[5]), [Some(before)]);
}

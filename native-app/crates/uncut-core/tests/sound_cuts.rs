//! Cuts by words lie in the quiet of the recording, whatever the transcript says.

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_core::Envelope;
use uncut_core::plan::Desk;
use uncut_core::transcript::{CutText, Speech, TextCutRequest, pauses_of};
use uncut_model::{JsonField, Project};

const SECONDS: f64 = 12.0;

/// A quiet room with a voice in these stretches.
fn room(voices: &[(f64, f64)]) -> Envelope {
    let level = |window: usize| {
        let at = window as f64 / 100.0;
        let is_voice = voices.iter().any(|(from, to)| (*from..*to).contains(&at));
        if is_voice { -22.0 } else { -70.0 }
    };
    let windows = (SECONDS * 100.0) as usize;
    Envelope::new(100.0, (0..windows).map(level).collect())
}

/// Words with the quiet beside them: 1 before, 2 after, or none for one of an older Uncut.
fn speech(words: &[(&str, f64, f64, Option<u8>)], voices: &[(f64, f64)]) -> Speech {
    let words = words.iter().map(|(text, start, end, quiet)| {
        let mut word = json!({ "text": text, "start": start, "end": end });
        if let Some(quiet) = quiet {
            word["q"] = (*quiet).into();
        }
        word
    });
    let words: Value = words.collect();
    let heard = json!({ "hasAudio": true, "language": "en", "seconds": SECONDS, "words": words });
    let loudness = json!({ "hasAudio": true, "envelope": room(voices).to_stored() });
    Speech::from_analyses(&heard, Some(&loudness)).unwrap()
}

fn cut(speech: &Speech, request: &TextCutRequest) -> CutText {
    let frames = SECONDS * 30.0;
    let project = json!({
        "format": "uncut/0", "name": "Talk", "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "media": [{ "id": "a", "kind": "video", "name": "a.mp4", "path": "media/a.mp4",
            "probe": { "frames": frames, "fps": 30, "hasAudio": true } }],
        "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
            { "id": "a", "type": "clip", "media": "a", "in": 0, "duration": frames }] }],
    });
    let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
    desk.cut_text("a", speech, request).unwrap()
}

fn seconds_cut(cut: &CutText) -> Vec<(f64, f64)> {
    let cuts = cut.cuts.iter();
    cuts.map(|cut| (cut.from / 30.0, cut.to / 30.0)).collect()
}

#[test]
fn a_filler_goes_whole_and_one_that_runs_into_a_word_stays() {
    let voices = [(1.0, 1.4), (1.7, 2.1), (2.4, 3.6)];
    let words = [
        ("So", 1.0, 1.4, Some(3)),
        ("um,", 1.7, 2.1, Some(3)),
        ("tie", 2.4, 2.8, Some(1)),
        ("uh", 2.8, 3.0, Some(0)),
        ("it", 3.0, 3.6, Some(2)),
    ];
    let speech = speech(&words, &voices);
    let request = TextCutRequest {
        fillers: true,
        ..TextCutRequest::default()
    };
    let made = cut(&speech, &request);
    let cuts = seconds_cut(&made);
    assert_eq!(cuts.len(), 1);
    let (from, to) = cuts[0];
    assert!(
        (1.4..=1.7).contains(&from) && (2.1..=2.4).contains(&to),
        "{cuts:?}"
    );
    assert_eq!(made.stuck_fillers, 1);
    assert!(made.notes[0].contains("runs into the words around it"));
}

#[test]
fn a_pause_is_quiet_and_never_holds_what_is_said() {
    // "two" has no word of its own, and "Step" got all the quiet before it, as whisper does.
    let voices = [(0.5, 1.0), (3.0, 3.3), (7.0, 7.4), (7.5, 8.0)];
    let words = [
        ("Here", 0.5, 1.0, None),
        ("Step", 3.6, 7.4, None),
        ("ask", 7.5, 8.0, None),
    ];
    let speech = speech(&words, &voices);
    let step = &speech.heard().words[1];
    assert_eq!((step.start, step.end), (7.0, 7.4));
    let pauses = pauses_of(&speech.transcript.words, &speech.sounds(), 0.5);
    let pauses: Vec<_> = pauses
        .iter()
        .map(|it| (it.start, it.end, it.after))
        .collect();
    let expected = [
        (0.0, 0.5, None),
        (1.0, 3.0, Some(0)),
        (3.3, 7.0, Some(0)),
        (8.0, SECONDS, Some(2)),
    ];
    assert_eq!(pauses, expected);
    let request = TextCutRequest {
        pauses: Some(0.5),
        ..TextCutRequest::default()
    };
    for (from, to) in seconds_cut(&cut(&speech, &request)) {
        let is_inside = |(start, end): &(f64, f64)| *start < to && from < *end;
        assert!(!voices.iter().any(is_inside), "{from} to {to}");
    }
}

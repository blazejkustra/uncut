//! Cutting by words, captions and subtitle files on a small talk. How they compare with the
//! TypeScript app is the judge's work (families transcript and captions).

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_core::captions::{CaptionsEdit, CaptionsRequest, Cards, WordFix};
use uncut_core::plan::Desk;
use uncut_core::plan::agent::expand_ops;
use uncut_core::subtitles::{
    SubtitleFormat, cues_of, read_subtitles, without_overlaps, write_subtitles,
};
use uncut_core::transcript::{
    CaptionsAsked, CutWords, FillerKind, Speech, TextCutRequest, Transcribed, Transcript,
    fillers_of,
};
use uncut_model::timeline::main_end;
use uncut_model::{
    CaptionMode, Edge, Item, ItemType, JsonField, Modules, Op, Project, validate_project,
};

/// Two takes on Main, with an animation on the first and the same words in both files.
fn desk() -> Desk {
    let probe = json!({ "frames": 300, "fps": 30, "hasAudio": true });
    let film = |id: &str| {
        json!({ "id": id, "kind": "video", "name": format!("{id}.mp4"),
            "path": format!("media/{id}.mp4"), "probe": probe })
    };
    let project = json!({
        "format": "uncut/0", "name": "Talk", "textLooks": 1,
        "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "media": [film("one"), film("two")],
        "tracks": [
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                { "id": "a", "type": "clip", "media": "one", "in": 0, "duration": 150,
                  "animation": { "loop": { "module": "move.pulse", "duration": 120 } } },
                { "id": "b", "type": "clip", "media": "two", "in": 0, "duration": 150 }] },
        ],
    });
    Desk::new(Arc::new(Project::from_value(project).unwrap()))
}

fn speech() -> Speech {
    let said = [
        ("Hello", 0.2, 0.6),
        ("um", 1.4, 1.7),
        ("there", 2.6, 3.0),
        ("friends.", 3.0, 3.6),
    ];
    let words = said.map(|(text, start, end)| json!({ "text": text, "start": start, "end": end }));
    let found = json!({ "hasAudio": true, "language": "en", "seconds": 10, "words": words });
    Speech::of(Transcript::from_analysis(&found).unwrap())
}

fn after(desk: &Desk, ops: &[uncut_model::Op]) -> Desk {
    Desk::new(desk.draft(ops).unwrap())
}

fn captioned() -> Desk {
    let desk = desk();
    let made = desk
        .make_captions(&speech(), &CaptionsRequest::new("one".to_owned()))
        .unwrap();
    after(&desk, &made.plan.ops)
}

#[test]
fn words_that_arent_there_are_refused() {
    let request = TextCutRequest {
        words: vec![CutWords {
            from: 0.0,
            to: 9.0,
            clip: None,
        }],
        ..TextCutRequest::default()
    };
    let refused = desk().cut_text("one", &speech(), &request);
    let problem = refused.err().unwrap();
    assert_eq!(
        problem,
        "The transcript has 4 words (w0–w3); there's no w9."
    );
}

/// The TypeScript planner makes a split without the id of the new piece, which no edit takes.
#[test]
fn words_after_the_end_of_a_clip_with_longer_sound_are_refused() {
    let mut project = desk().project().to_value();
    let clip =
        json!({ "id": "a", "type": "clip", "media": "one", "in": 0, "duration": 20, "link": "l" });
    project["tracks"][0]["items"][0] = clip;
    project["tracks"].as_array_mut().unwrap().push(json!(
        { "id": "mic", "kind": "audio", "name": "Mic", "items": [
            { "id": "said", "type": "audio", "media": "two", "start": 0, "in": 0, "duration": 150, "link": "l" }] }
    ));
    let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
    let word = |index: f64| CutWords {
        from: index,
        to: index,
        clip: Some("a".to_owned()),
    };
    let request = TextCutRequest {
        words: vec![word(1.0), word(3.0)],
        ..TextCutRequest::default()
    };
    let refused = desk.cut_text("two", &speech(), &request);
    assert_eq!(
        refused.err().unwrap(),
        "That cut doesn't work: the sound linked to a says those words after it ends."
    );
}

/// The TypeScript planner writes the length it finds for the second media into the op of the first.
#[test]
fn cutting_a_second_media_leaves_the_ops_of_the_first_alone() {
    let mut project = desk().project().to_value();
    project["tracks"][0]["items"][0]["link"] = "l".into();
    project["media"][1]["kind"] = "audio".into();
    project["tracks"].as_array_mut().unwrap().push(json!(
        { "id": "mic", "kind": "audio", "name": "Mic", "items": [
            { "id": "said", "type": "audio", "media": "two", "start": 0, "in": 0, "duration": 150, "link": "l" }] }
    ));
    let main = project["tracks"][0]["items"].as_array_mut().unwrap();
    main[1]["media"] = "one".into();
    let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
    let transcribed: Transcribed = [("one", speech()), ("two", speech())]
        .map(|(media, speech)| (media.to_owned(), speech))
        .into();
    let cut = desk.remove_fillers(&transcribed, None).unwrap();
    let sent: Value = cut.plan.ops.iter().map(JsonField::to_value).collect();
    let plain = desk.draft(&cut.plan.ops).unwrap();
    assert!(sent.as_array().is_some_and(|ops| !ops.is_empty()));
    for item in &plain.main_track().unwrap().items {
        let length = item.animation.as_ref().map(|moves| moves.to_value());
        let length = length.and_then(|moves| moves["loop"]["duration"].as_f64());
        assert!(length.is_none_or(|length| length <= item.duration));
    }
}

#[test]
fn an_ah_is_a_filler_only_between_two_silences() {
    let word = |text: &str, start: f64, quiet: u8| json!({ "text": text, "start": start, "end": start + 0.3, "q": quiet });
    let words = [
        word("Ah,", 0.5, 3),
        word("one", 1.5, 3),
        word("ah", 2.0, 1),
        word("ah!", 2.4, 2),
    ];
    let found = json!({ "hasAudio": true, "language": "en", "seconds": 5, "words": words });
    let fillers = |found: &Value| {
        let transcript = Transcript::from_analysis(found).unwrap();
        let fillers = fillers_of(&transcript).into_iter();
        fillers
            .map(|filler| (filler.index, filler.kind))
            .collect::<Vec<_>>()
    };
    assert_eq!(fillers(&found), [(0, FillerKind::Hesitation)]);
    let mut unplaced = found;
    unplaced["words"][0].as_object_mut().unwrap().remove("q");
    assert_eq!(fillers(&unplaced), []);
}

#[test]
fn an_agents_fix_shows_in_the_card() {
    let desk = captioned();
    let id = desk.project().tracks[0].items[0].id.clone();
    let ops = [json!({ "op": "edit_captions", "item": id,
        "words": [{ "word": "w0", "text": "Goodbye" }] })];
    let placed = expand_ops(desk.project(), &ops, &Default::default()).unwrap();
    assert_eq!(placed.ops[0]["op"], "update_item");

    let edit = CaptionsEdit {
        words: vec![WordFix {
            index: 0.0,
            text: Some("Goodbye".to_owned()),
        }],
        ..CaptionsEdit::default()
    };
    let desk = after(&desk, &desk.edit_captions(&id, &edit).unwrap().ops);
    let cards = Cards::new(desk.project(), &desk.project().tracks[0].items[0]);
    assert!(cards.list()[0].text.starts_with("Goodbye"));
}

#[test]
fn no_word_of_a_sentence_is_left_alone_on_a_card() {
    let said = "This is the coast in the early morning. \
                The light comes in low, and the water is quiet.";
    let starts = (0..).map(|index| f64::from(index) * 0.45);
    let words = said.split(' ').zip(starts);
    let words =
        words.map(|(text, start)| json!({ "text": text, "start": start, "end": start + 0.45 }));
    let words: Vec<_> = words.collect();
    let found = json!({ "hasAudio": true, "language": "en", "seconds": 10, "words": words });
    let speech = Speech::of(Transcript::from_analysis(&found).unwrap());
    let request = CaptionsRequest::new("one".to_owned());
    let mut project = desk().project().to_value();
    project["tracks"][0]["items"][0]["duration"] = json!(300);
    let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
    let made = desk.make_captions(&speech, &request).unwrap();
    let desk = after(&desk, &made.plan.ops);
    let cards = Cards::new(desk.project(), &desk.project().tracks[0].items[0]);
    let texts: Vec<_> = cards.list().into_iter().map(|card| card.text).collect();
    assert_eq!(
        texts,
        [
            "This is the coast in",
            "the early morning.",
            "The light comes in low,",
            "and the water is quiet.",
        ]
    );
}

#[test]
fn two_voices_at_once_have_whole_cards_in_turns() {
    let said = "We walk down to the water every evening.";
    let words = said.split(' ').enumerate().map(|(index, text)| {
        let start = index as f64 * 0.4;
        json!({ "text": text, "start": start, "end": start + 0.3 })
    });
    let voice = |id: &str, start: u32| {
        json!({ "id": id, "kind": "audio", "name": id, "items": [
            { "id": format!("{id}-1"), "type": "audio", "media": "one", "in": 0, "start": start, "duration": 100 }] })
    };
    let mut project = desk().project().to_value();
    let captions = json!({ "id": "captions", "type": "captions", "source": "one", "start": 0,
        "duration": 300, "anyTrack": true, "words": words.collect::<Vec<_>>() });
    project["tracks"] = json!([
        { "id": "text", "kind": "text", "name": "Text", "items": [captions] },
        { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] },
        voice("first", 0), voice("second", 50),
    ]);
    let project = Project::from_value(project).unwrap();
    let cards = Cards::new(&project, &project.tracks[0].items[0]);
    let texts: Vec<_> = cards
        .as_slice()
        .iter()
        .map(|card| card.line_texts().join(" "))
        .collect();
    let halves = ["We walk down to the", "water every evening."];
    assert_eq!(texts, [halves[0], halves[0], halves[1], halves[1]]);
    let first = &cards.as_slice()[0];
    assert_eq!((first.from, first.to), (0.0, 50.0));
}

#[test]
fn subtitles_come_back_from_their_file() {
    let desk = captioned();
    let cues = without_overlaps(&cues_of(&desk));
    assert!(!cues.is_empty());
    for format in [SubtitleFormat::Srt, SubtitleFormat::Vtt] {
        let file = write_subtitles(&cues, 30.0, format);
        let name = format!("talk.{}", format.ending());
        let read = read_subtitles(&file, &name).unwrap();
        assert_eq!((read.format, read.skipped), (format, 0));
        let imported = desk
            .import_subtitles(&read.cues, &name, &mut HashSet::new())
            .unwrap();
        let mut alone = after(&desk, &imported.plan.ops).project().to_value();
        let tracks = alone["tracks"].as_array_mut().unwrap();
        tracks.retain(|track| track["items"][0]["type"] != "captions");
        let alone = Desk::new(Arc::new(Project::from_value(alone).unwrap()));
        assert_eq!(cues_of(&alone), cues);
        assert_eq!(write_subtitles(&cues_of(&alone), 30.0, format), file);
    }
}

fn transcribed() -> Transcribed {
    [("one", speech()), ("two", speech())]
        .map(|(media, speech)| (media.to_owned(), speech))
        .into()
}

fn asked() -> CaptionsAsked {
    CaptionsAsked {
        mode: CaptionMode::Line,
        look: "text.caption".to_owned(),
        style: None,
    }
}

fn captions(desk: &Desk) -> Vec<Item> {
    let tracks = desk.project().tracks.iter();
    let items = tracks.flat_map(|track| &track.items);
    let items = items.filter(|item| item.item_type == ItemType::Captions);
    items.map(|item| (**item).clone()).collect()
}

fn texts(desk: &Desk, item: &Item) -> Vec<(f64, String)> {
    let cards = Cards::new(desk.project(), item).list();
    cards
        .into_iter()
        .map(|card| (card.from, card.text))
        .collect()
}

#[test]
fn several_takes_share_one_lane_of_captions() {
    let desk = desk();
    let made = desk
        .make_all_captions(&transcribed(), &asked(), None)
        .unwrap();
    let desk = after(&desk, &made.plan.ops);
    let [lane] = &captions(&desk)[..] else {
        panic!("one captions item");
    };
    let cards = texts(&desk, lane);
    let of_the_second = cards.iter().filter(|(from, _)| *from >= 150.0).count();
    assert_eq!(of_the_second * 2, cards.len(), "{cards:?}");

    let problems = validate_project(&desk.project().to_value(), &Modules::default());
    let problems = problems.iter().filter(|it| it.code != "unknown-module");
    assert_eq!(problems.count(), 0);

    let without = desk.remove_media("one").unwrap();
    let desk = after(&desk, &without.plan.ops);
    assert_eq!(captions(&desk)[0].captioned_media(), ["two"]);
    assert_eq!(texts(&desk, &captions(&desk)[0])[0].1, "Hello um");
}

/// Uncut made a lane for each take before.
#[test]
fn remade_captions_of_several_lanes_become_one_and_keep_the_fixes() {
    let desk = desk();
    let old = |id: &str, start: f64| {
        let request = CaptionsRequest::new(id.to_owned());
        let made = desk.make_captions(&speech(), &request).unwrap();
        let mut item = captions(&after(&desk, &made.plan.ops)).remove(0).to_value();
        item["id"] = json!(format!("captions-{id}"));
        item["edits"] = json!([{ "word": start, "text": id }]);
        json!({ "id": format!("lane-{id}"), "kind": "text", "name": "Captions", "items": [item] })
    };
    let mut project = desk.project().to_value();
    let tracks = project["tracks"].as_array_mut().unwrap();
    tracks.splice(0..0, [old("one", 0.0), old("two", 3.0)]);
    let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
    assert_eq!(captions(&desk).len(), 2);

    let made = desk
        .make_all_captions(&transcribed(), &asked(), None)
        .unwrap();
    assert!(made.is_remade);
    let desk = after(&desk, &made.plan.ops);
    let [lane] = &captions(&desk)[..] else {
        panic!("one captions item");
    };
    let edits: Value = lane
        .edits
        .iter()
        .flatten()
        .map(JsonField::to_value)
        .collect();
    assert_eq!(
        edits,
        json!([{ "word": 0, "text": "one" }, { "word": 7, "text": "two" }])
    );
    assert_eq!(desk.project().tracks.len(), 2);
}

#[test]
fn a_sentence_without_its_first_filler_starts_with_a_capital() {
    let said = [("Um,", 0.2, 0.6), ("today", 1.0, 1.4), ("we", 1.4, 1.6)];
    let words = said.map(|(text, start, end)| json!({ "text": text, "start": start, "end": end }));
    let found = json!({ "hasAudio": true, "language": "en", "seconds": 10, "words": words });
    let speech = Speech::of(Transcript::from_analysis(&found).unwrap());
    let request = CaptionsRequest {
        hide_fillers: Some(true),
        ..CaptionsRequest::new("one".to_owned())
    };
    let made = desk().make_captions(&speech, &request).unwrap();
    let desk = after(&desk(), &made.plan.ops);
    assert_eq!(texts(&desk, &captions(&desk)[0])[0].1, "Today we");
}

/// Captions made over the clips of both takes, which are 300 frames long.
fn made_over_all() -> Desk {
    let desk = desk();
    let made = desk
        .make_all_captions(&transcribed(), &asked(), None)
        .unwrap();
    after(&desk, &made.plan.ops)
}

#[test]
fn captions_grow_with_the_film_until_they_are_trimmed() {
    let desk = made_over_all();
    let lane = captions(&desk).remove(0);
    let shorten = desk.trim("b", Edge::End, -30.0, None).unwrap();
    let shorter = after(&desk, &shorten.plan.ops);
    assert_eq!(captions(&shorter)[0].duration, 270.0);
    let back = shorter.trim("b", Edge::End, 30.0, None).unwrap();
    assert_eq!(captions(&after(&shorter, &back.plan.ops))[0], lane);

    let length = json!({ "op": "update_item", "item": lane.id, "set": { "duration": 100 } });
    let trims = [
        desk.trim(&lane.id, Edge::End, -200.0, None)
            .unwrap()
            .plan
            .ops,
        desk.trim(&lane.id, Edge::Start, 160.0, None)
            .unwrap()
            .plan
            .ops,
        vec![Op::from_value(length).unwrap()],
    ];
    for trim in trims {
        let trimmed = after(&desk, &trim);
        let block = captions(&trimmed).remove(0);
        assert_eq!(block.covers_main, None);
        let within = block.start.unwrap()..=block.start.unwrap() + block.duration;
        let cards = Cards::new(trimmed.project(), &block);
        assert!(!cards.as_slice().is_empty());
        for card in cards.as_slice() {
            assert!(within.contains(&card.from) && within.contains(&card.to));
        }
        let shorter = after(&trimmed, &shorten.plan.ops);
        let end = |item: &Item| item.start.unwrap() + item.duration;
        let left = &captions(&shorter)[0];
        assert_eq!(
            (left.start, end(left)),
            (block.start, end(&block).min(270.0))
        );
    }
}

#[test]
fn split_captions_have_the_words_of_each_half_and_stay_split_when_remade() {
    let desk = made_over_all();
    let lane = captions(&desk).remove(0);
    let all = texts(&desk, &lane);
    let second_word = Cards::new(desk.project(), &lane).as_slice()[0].words[1].from;

    let split = desk
        .split(std::slice::from_ref(&lane.id), second_word)
        .unwrap();
    let halved = after(&desk, &split.plan.ops);
    assert_eq!(halved.project().main_track(), desk.project().main_track());
    let halves = captions(&halved);
    let [first, second] = &halves[..] else {
        panic!("two captions items");
    };
    assert_eq!(first.style, second.style);
    let said = |item: &Item| -> String {
        let texts = texts(&halved, item).into_iter().map(|(_, text)| text);
        texts.collect::<Vec<_>>().join(" ")
    };
    assert_eq!(said(first), "Hello");
    let whole: Vec<_> = all.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(format!("Hello {}", said(second)), whole.join(" "));

    let away = halved.split(std::slice::from_ref(&first.id), 200.0);
    assert_eq!(
        away.unwrap_err(),
        "Move the playhead over the selected item to split it."
    );
    let closed = halved
        .delete_closing_up(std::slice::from_ref(&first.id))
        .unwrap();
    assert_eq!(&captions(&after(&halved, &closed.ops))[0], second);

    let fix = CaptionsEdit {
        words: vec![WordFix {
            index: 1.0,
            text: Some("hm".to_owned()),
        }],
        ..CaptionsEdit::default()
    };
    let fixed = halved.edit_captions(&second.id, &fix).unwrap();
    let halved = after(&halved, &fixed.ops);
    let remade = halved
        .make_all_captions(&transcribed(), &asked(), None)
        .unwrap();
    assert_eq!(after(&halved, &remade.plan.ops).project(), halved.project());
}

/// Captions in pieces that end at these frames, the second of which has keys.
fn in_pieces(ends: &[f64]) -> Desk {
    let mut desk = made_over_all();
    for end in ends {
        let last = captions(&desk).pop().unwrap();
        let split = desk.split(&[last.id], *end).unwrap();
        desk = after(&desk, &split.plan.ops);
    }
    let second = &captions(&desk)[1];
    let last_frame = second.duration - 1.0;
    let keys = json!([{ "frame": 0, "y": 900 }, { "frame": last_frame, "y": 200 }]);
    let keyed = json!({ "op": "update_item", "item": second.id, "set": { "keys": keys } });
    after(&desk, &[Op::from_value(keyed).unwrap()])
}

fn places(desk: &Desk) -> Vec<(f64, f64)> {
    let pieces = captions(desk).into_iter();
    pieces
        .map(|piece| (piece.start.unwrap(), piece.duration))
        .collect()
}

#[test]
fn pieces_of_captions_stay_with_their_words() {
    let desk = in_pieces(&[150.0, 220.0]);
    let said = |desk: &Desk, piece: usize| -> Vec<String> {
        let texts = texts(desk, &captions(desk)[piece]).into_iter();
        texts.map(|(_, text)| text).collect()
    };
    let key_frames = |desk: &Desk| -> Vec<f64> {
        let keys = captions(desk).swap_remove(1).keys.unwrap();
        keys.iter().map(|key| key.frame).collect()
    };
    assert_eq!(places(&desk), [(0.0, 150.0), (150.0, 70.0), (220.0, 80.0)]);

    let trim = desk.trim("a", Edge::End, -30.0, None).unwrap();
    let trimmed = after(&desk, &trim.plan.ops);
    assert_eq!(
        places(&trimmed),
        [(0.0, 120.0), (120.0, 70.0), (190.0, 80.0)]
    );
    assert_eq!(said(&trimmed, 1), said(&desk, 1));
    assert_eq!(key_frames(&trimmed), [0.0, 69.0]);

    let deleted = desk.delete_closing_up(&["a".to_owned()]).unwrap();
    let deleted = after(&desk, &deleted.ops);
    assert_eq!(places(&deleted), [(0.0, 70.0), (70.0, 80.0)]);
    assert_eq!(
        texts(&deleted, &captions(&deleted)[0]).len(),
        said(&desk, 1).len()
    );

    let faster = desk.set_speed("b", 2.0, None).unwrap();
    let faster = after(&desk, &faster.plan.ops);
    assert_eq!(
        places(&faster),
        [(0.0, 150.0), (150.0, 35.0), (185.0, 40.0)]
    );
    assert_eq!(key_frames(&faster), [0.0, 35.0]);

    let words = [CutWords {
        from: 0.0,
        to: 0.0,
        clip: Some("b".to_owned()),
    }];
    let request = TextCutRequest {
        words: words.to_vec(),
        ..TextCutRequest::default()
    };
    let cut = desk.cut_text("two", &speech(), &request).unwrap();
    let cut = Desk::new(cut.project);
    let gone = main_end(desk.project()) - main_end(cut.project());
    assert!(gone > 0.0);
    assert_eq!(
        places(&cut),
        [(0.0, 150.0), (150.0, 70.0 - gone), (220.0 - gone, 80.0)]
    );

    let remade = trimmed
        .make_all_captions(&transcribed(), &asked(), None)
        .unwrap();
    let remade = after(&trimmed, &remade.plan.ops);
    assert_eq!(captions(&remade), captions(&trimmed));
}

/// A talk without a pause or a full stop, captioned, whose first 60 frames are locked.
fn locked_talk() -> Desk {
    let words = (0..30).map(|index| {
        let start = f64::from(index) * 0.3;
        json!({ "text": format!("word{index}"), "start": start, "end": start + 0.3 })
    });
    let words: Vec<_> = words.collect();
    let found = json!({ "hasAudio": true, "language": "en", "seconds": 10, "words": words });
    let speech = Speech::of(Transcript::from_analysis(&found).unwrap());
    let request = CaptionsRequest::new("one".to_owned());
    let made = desk().make_captions(&speech, &request).unwrap();
    let mut project = after(&desk(), &made.plan.ops).project().to_value();
    project["sections"] = json!([{ "id": "kept", "start": 0, "end": 60, "state": "locked" }]);
    Desk::new(Arc::new(Project::from_value(project).unwrap()))
}

fn locked_texts(desk: &Desk) -> Vec<(f64, String)> {
    let cards = texts(desk, &captions(desk)[0]).into_iter();
    cards.filter(|(from, _)| *from < 60.0).collect()
}

#[test]
fn speech_around_a_locked_section_changes_and_its_cards_stay() {
    let desk = locked_talk();
    let shown = locked_texts(&desk);
    for frames in [-40.0, 13.0, 31.0, 54.0, 90.0] {
        let trim = desk.trim("a", Edge::End, frames, None).unwrap();
        let trimmed = after(&desk, &trim.plan.ops);
        assert_eq!(locked_texts(&trimmed), shown, "{frames}");
        let back = trimmed.trim("a", Edge::End, -frames, None).unwrap();
        let back = after(&trimmed, &back.plan.ops);
        assert_eq!(locked_texts(&back), shown, "{frames} and back");
    }
    let to_the_section = desk.trim("a", Edge::End, -89.0, None).unwrap();
    assert!(desk.draft(&to_the_section.plan.ops).is_ok());

    let lane = captions(&desk).remove(0);
    let edit = CaptionsEdit {
        words: vec![WordFix {
            index: 1.0,
            text: Some("other".to_owned()),
        }],
        ..CaptionsEdit::default()
    };
    let fix = desk.edit_captions(&lane.id, &edit).unwrap();
    assert!(desk.draft(&fix.ops).is_err());
}

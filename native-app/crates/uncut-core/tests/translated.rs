//! Captions in another language follow the words they translate.

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_core::Timeline;
use uncut_core::captions::{
    CaptionsEdit, CaptionsRequest, Card, Cards, LanguagePlace, TranslationState, WordFix,
};
use uncut_core::plan::Desk;
use uncut_core::transcript::{Speech, Transcript};
use uncut_model::{Item, ItemType, JsonField, Modules, Op, Project, validate_project};

const FIRST: &str = "Dzisiaj pokażę wam, jak robimy filmy.";
const SECOND: &str =
    "Najpierw nagrywamy całą rozmowę, a potem wycinamy z niej wszystko, co niepotrzebne.";
const THIRD: &str = "To naprawdę działa.";
const ENGLISH: [&str; 3] = [
    "Today I'll show you how we make our films.",
    "First we record the whole conversation, and then we cut out everything that isn't needed.",
    "It really works.",
];

/// Three sentences, a word every 0.4 s, with a second between the sentences.
fn speech() -> Speech {
    let mut words = Vec::new();
    let mut at = 0.0;
    for sentence in [FIRST, SECOND, THIRD] {
        for word in sentence.split(' ') {
            words.push(json!({ "text": word, "start": at, "end": at + 0.38 }));
            at += 0.4;
        }
        at += 1.0;
    }
    let found = json!({ "hasAudio": true, "language": "pl", "seconds": 12, "words": words });
    Speech::of(Transcript::from_analysis(&found).unwrap())
}

fn captioned() -> Desk {
    let project = json!({
        "format": "uncut/0", "name": "Talk", "textLooks": 1,
        "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "media": [{ "id": "talk", "kind": "video", "name": "talk.mp4", "path": "media/talk.mp4",
            "probe": { "frames": 360, "fps": 30, "hasAudio": true } }],
        "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
            { "id": "a", "type": "clip", "media": "talk", "in": 0, "duration": 360 }] }],
    });
    let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
    let request = CaptionsRequest::new("talk".to_owned());
    let made = desk.make_captions(&speech(), &request).unwrap();
    after(&desk, &made.plan.ops)
}

fn after(desk: &Desk, ops: &[Op]) -> Desk {
    Desk::new(desk.draft(ops).unwrap())
}

fn captions(desk: &Desk) -> Vec<Arc<Item>> {
    let tracks = desk.project().tracks.iter();
    let items = tracks.flat_map(|track| &track.items);
    let captions = items.filter(|item| item.item_type == ItemType::Captions);
    captions.cloned().collect()
}

fn translated() -> Desk {
    let desk = captioned();
    let id = &captions(&desk)[0].id;
    let cards = desk.translation_cards(id, "en").unwrap();
    let ids = cards.iter().map(|card| card.id.clone());
    let texts: Vec<_> = ids.zip(ENGLISH.map(str::to_owned)).collect();
    let plan = desk
        .translate_captions(id, "en", Some("pl"), &texts)
        .unwrap();
    after(&desk, &plan.ops)
}

fn english(desk: &Desk, item: &Item) -> Vec<Card> {
    let cards = Cards::in_language(desk.project(), item, Some("en"));
    cards.as_slice().to_vec()
}

fn said(cards: &[Card]) -> String {
    let texts = cards.iter().map(|card| card.line_texts().join(" "));
    texts.collect::<Vec<_>>().join(" ")
}

fn states(desk: &Desk) -> Vec<(String, TranslationState)> {
    let cards = desk.translation_cards(&captions(desk)[0].id, "en").unwrap();
    let cards = cards.into_iter();
    cards.map(|card| (card.id, card.state)).collect()
}

fn open_cards(desk: &Desk) -> Vec<String> {
    let states = states(desk).into_iter();
    let open = states.filter(|(_, state)| *state != TranslationState::Done);
    open.map(|(id, _)| id).collect()
}

fn play(desk: &Desk, items: Value) -> Desk {
    let mut project = desk.project().to_value();
    project["tracks"][1]["items"] = items;
    Desk::new(Arc::new(Project::from_value(project).unwrap()))
}

#[test]
fn a_talk_is_translated_by_its_sentences() {
    let desk = captioned();
    let id = &captions(&desk)[0].id;
    let cards = desk.translation_cards(id, "en").unwrap();
    let originals: Vec<_> = cards.iter().map(|card| &*card.original).collect();
    assert_eq!(originals, [FIRST, SECOND, THIRD]);
    assert!(
        cards
            .iter()
            .all(|card| card.state == TranslationState::Missing)
    );

    let desk = translated();
    let item = &captions(&desk)[0];
    assert_eq!(item.language.as_deref(), Some("pl"));
    let problems = validate_project(&desk.project().to_value(), &Modules::default());
    let problems: Vec<_> = problems
        .iter()
        .filter(|it| it.code != "unknown-module")
        .collect();
    assert!(problems.is_empty(), "{problems:?}");

    let cards = english(&desk, item);
    assert_eq!(said(&cards), ENGLISH.join(" "));
    assert!(cards.is_sorted_by(|one, next| one.to <= next.from));
    for card in &cards {
        let lines = card.line_texts();
        assert!(
            lines.len() == 1 && lines[0].chars().count() <= 32,
            "{lines:?}"
        );
        let letters = lines[0].chars().count() as f64;
        assert!(letters / ((card.to - card.from) / 30.0) <= 21.0, "{card:?}");
    }
    let last = cards.last().unwrap();
    assert!(last.from >= 276.0, "{last:?}");
}

#[test]
fn refuses_what_isnt_a_card_or_a_translation() {
    let desk = captioned();
    let id = &captions(&desk)[0].id;
    let refused = |language: &str, card: &str, text: &str| {
        let texts = [(card.to_owned(), text.to_owned())];
        desk.translate_captions(id, language, Some("pl"), &texts)
            .err()
            .unwrap()
    };
    assert_eq!(
        refused("en", "w3", "Hi"),
        "There's no card w3 in these captions."
    );
    assert_eq!(refused("en", "w0", " "), "Card w0 has no text.");
    assert_eq!(
        refused("pl", "w0", "Hi"),
        "The captions are spoken in Polish: choose another language."
    );
    assert!(refused("tlh", "w0", "Hi").starts_with("Uncut has no language \"tlh\"."));
}

#[test]
fn a_translation_follows_the_cuts() {
    let desk = translated();
    let clip = |id: &str, from: f64, length: f64| json!({ "id": id, "type": "clip", "media": "talk", "in": from, "duration": length });

    // Only the pause after the first sentence is gone.
    let closer = play(&desk, json!([clip("a", 0.0, 75.0), clip("b", 95.0, 265.0)]));
    assert_eq!(open_cards(&closer), [""; 0]);

    // The middle of the second sentence is gone: its card has the time that is left.
    let cut = play(
        &desk,
        json!([clip("a", 0.0, 130.0), clip("b", 200.0, 160.0)]),
    );
    let cards = english(&cut, &captions(&cut)[0]);
    assert_eq!(said(&cards), ENGLISH.join(" "));
    let [open] = &open_cards(&cut)[..] else {
        panic!("one card to translate again");
    };
    let id = captions(&cut)[0].id.clone();
    let texts = [(
        open.clone(),
        "First we record what isn't needed.".to_owned(),
    )];
    let plan = cut.translate_captions(&id, "en", None, &texts).unwrap();
    let again = after(&cut, &plan.ops);
    assert_eq!(open_cards(&again), [""; 0]);
    assert_eq!(states(&again).len(), 3);
    let ends = cards.iter().map(|card| card.to).fold(0.0, f64::max);
    assert!(ends <= 290.0, "{ends}");

    // The first one is gone, and the last one comes before the second, twice as fast.
    let mut fast = clip("b", 230.0, 60.0);
    fast["speed"] = json!(2);
    let moved = play(&desk, json!([fast, clip("a", 100.0, 130.0)]));
    let cards = english(&moved, &captions(&moved)[0]);
    assert_eq!(said(&cards), format!("{} {}", ENGLISH[2], ENGLISH[1]));
    assert!(cards[0].to <= 65.0, "{cards:?}");
    assert_eq!(states(&moved).len(), 2);
}

#[test]
fn a_changed_word_marks_its_card_alone() {
    let desk = translated();
    let id = captions(&desk)[0].id.clone();
    let fix = CaptionsEdit {
        words: vec![WordFix {
            index: 5.0,
            text: Some("podcasty.".to_owned()),
        }],
        ..CaptionsEdit::default()
    };
    let desk = after(&desk, &desk.edit_captions(&id, &fix).unwrap().ops);
    assert_eq!(open_cards(&desk), ["w0"]);

    let texts = [(
        "w0".to_owned(),
        "Today I'll show you how we make podcasts.".to_owned(),
    )];
    let plan = desk.translate_captions(&id, "en", None, &texts).unwrap();
    assert_eq!(plan.summary, "Change the English text of a caption");
    let desk = after(&desk, &plan.ops);
    assert_eq!(open_cards(&desk), [""; 0]);
}

/// The words of a new transcript are others, but they are said at the same time.
#[test]
fn remade_captions_keep_their_translation() {
    let desk = translated();
    let mut heard = speech();
    heard.transcript.words.remove(1);
    let request = CaptionsRequest::new("talk".to_owned());
    let made = desk.make_captions(&heard, &request).unwrap();
    let desk = after(&desk, &made.plan.ops);
    assert_eq!(
        said(&english(&desk, &captions(&desk)[0])),
        ENGLISH.join(" ")
    );
    let states: Vec<_> = states(&desk).into_iter().map(|(_, state)| state).collect();
    assert_eq!(states[0], TranslationState::Changed);
    assert_eq!(states[1..], [TranslationState::Done; 2]);
}

#[test]
fn two_languages_show_one_below_the_other() {
    let desk = translated();
    let id = captions(&desk)[0].id.clone();
    let texts_at = |desk: &Desk, frame: f64| -> Vec<(String, f64, f64)> {
        let visuals = Timeline::new(desk.project()).visuals_at(frame);
        let cards = visuals.iter().filter(|visual| visual.item.id == id);
        let cards = cards.map(|visual| {
            let style = visual.item.style.as_ref().unwrap();
            let bottom = visual.item.transform.as_ref().unwrap().y.unwrap();
            (
                visual.item.text.clone().unwrap(),
                style["size"].as_f64().unwrap(),
                bottom,
            )
        });
        cards.collect()
    };
    let spoken = texts_at(&desk, 285.0).remove(0);
    assert_eq!(spoken.0, THIRD);

    let both = desk
        .place_language(&id, "en", LanguagePlace::Below)
        .unwrap();
    let both = after(&desk, &both.ops);
    let [first, second] = &texts_at(&both, 285.0)[..] else {
        panic!("two cards");
    };
    assert_eq!((&*first.0, &*second.0), (THIRD, ENGLISH[2]));
    assert!(second.1 < first.1 && first.2 < second.2);
    assert_eq!(second.2, spoken.2);

    let alone = both
        .place_language(&id, "en", LanguagePlace::Alone)
        .unwrap();
    let alone = after(&both, &alone.ops);
    let [only] = &texts_at(&alone, 285.0)[..] else {
        panic!("one card");
    };
    assert_eq!((&*only.0, only.2), (ENGLISH[2], spoken.2));

    let removed = after(&alone, &alone.remove_translation(&id, "en").unwrap().ops);
    assert_eq!(texts_at(&removed, 285.0), [spoken]);
}

#[test]
fn halves_of_split_captions_are_translated_as_one() {
    let desk = captioned();
    let id = captions(&desk)[0].id.clone();
    let split = after(
        &desk,
        &desk
            .split(std::slice::from_ref(&id), 100.0)
            .unwrap()
            .plan
            .ops,
    );
    let cards = split.translation_cards(&id, "en").unwrap();
    assert_eq!(cards.len(), 3);
    let texts: Vec<_> = cards
        .iter()
        .map(|card| card.id.clone())
        .zip(ENGLISH.map(str::to_owned))
        .collect();
    let plan = split
        .translate_captions(&id, "en", Some("pl"), &texts)
        .unwrap();
    let split = after(&split, &plan.ops);
    let halves = captions(&split);
    let said: Vec<_> = halves
        .iter()
        .map(|half| said(&english(&split, half)))
        .collect();
    assert_eq!(said[0], ENGLISH[0]);
    assert_eq!(said[1], ENGLISH[1..].join(" "));
}

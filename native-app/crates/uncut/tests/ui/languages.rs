//! Captions in another language: the agent translates them, the words are changed by hand, and the
//! Export sheet offers every language.

use std::fs;

use serde_json::{Value, json};

use crate::app::App;
use crate::captions::{find_file, item, make, on_captions, open_card, select};
use crate::inspector::pick;
use crate::studio::{named, ready};
use crate::talk::{Talk, count, word};

const FIRST: &str = "Witamy w cichym porcie.";
const SECOND: &str = "Łodzie odpływają codziennie o świcie.";

fn translate(cards: &[(&str, &str)], show: Option<&str>) -> Value {
    let cards = cards.iter();
    let cards: Vec<_> = cards
        .map(|(card, text)| json!({ "card": card, "text": text }))
        .collect();
    let mut asked = json!({ "language": "pl", "cards": cards });
    if let Some(show) = show {
        asked["show"] = show.into();
    }
    json!({ "tool": "captions_translate", "args": asked })
}

fn polish(app: &mut App) -> Value {
    item(app)["translations"][0]["cards"].clone()
}

#[test]
fn captions_are_translated_by_the_agent_changed_by_hand_and_written_in_every_language() {
    let work = json!([
        [translate(&[("w0", FIRST), ("w7", SECOND)], Some("below"))],
        [translate(&[("w0", "Witamy w spokojnym porcie.")], None)],
    ]);
    let talk = Talk::new().with_agents(&work);
    let mut app = talk.read();
    ready(&mut app);
    make(&mut app);
    select(&mut app);
    app.until("the styles", |app| app.find("Karaoke").is_some());
    app.press("Karaoke");
    app.press("Translate the captions");
    pick(&mut app, "Language to translate to, Polish", "Arabic");
    pick(&mut app, "Language to translate to, Arabic", "German");
    pick(&mut app, "Language to translate to, German", "Polish");
    pick(
        &mut app,
        "Where the translation shows, In the picture",
        "Below the spoken words",
    );
    app.picture("translate-panel");
    app.press("Translate");
    select(&mut app);
    app.until("the translation", |app| {
        polish(app).as_array().is_some_and(|it| it.len() == 2)
    });
    assert_eq!(item(&mut app)["shown"], json!(["spoken", "pl"]));
    app.wait();
    app.picture("two-languages");

    let text = named(&mut app, "Change the translation: Witamy");
    app.click(text);
    app.key("cmd+a");
    app.write("Witajcie w cichym porcie.");
    app.picture("translation-typed");
    app.key("return");
    app.until("the text by hand", |app| {
        polish(app)[0]["text"] == "Witajcie w cichym porcie."
    });

    open_card(&mut app, "the quiet");
    app.press("Fix quiet");
    app.write("calm");
    app.key("return");
    app.until("the mark", |app| app.says("1 original changed"));
    app.picture("original-changed");
    app.press("Translate again");
    app.until("the new translation", |app| {
        polish(app)[0]["text"] == "Witamy w spokojnym porcie."
    });
    assert!(!app.says("1 original changed"));

    pick(&mut app, "In the picture, English (spoken)", "Polish");
    app.until("Polish alone", |app| item(app)["shown"] == json!(["pl"]));
    let note = "A translation has no times of its own words, so its cards show whole.";
    assert!(app.says(note));
    app.picture("polish-alone");
    let second = on_captions(&mut app, 150.0);
    app.double_click(second);
    app.wait();
    app.picture("card-opened");
    app.key("cmd+a");
    app.write("Łodzie odpływają o świcie.");
    app.key("return");
    app.until("the second card", |app| {
        polish(app)[1]["text"] == "Łodzie odpływają o świcie."
    });

    app.press("Export");
    pick(&mut app, "Subtitles file, None", ".srt");
    app.picture("export-languages");
    let languages = named(&mut app, "Languages of the subtitles, English, Polish");
    app.click(languages);
    app.picture("export-languages-menu");
    app.key("escape");
    app.key("escape");
    app.press("Export");
    app.press("Write only the subtitles files");
    app.until("written", |app| app.state()["toast"].is_string());
    let written = |ending: &str| fs::read_to_string(find_file(&talk, &app, ending)).unwrap();
    assert!(written(".en.srt").contains("harbour"));
    assert!(written(".pl.srt").contains("Łodzie"));
}

#[test]
fn a_card_that_lost_words_is_translated_again_alone() {
    let work = json!([
        [translate(&[("w0", FIRST), ("w7", SECOND)], Some("below"))],
        [translate(&[("w7", "Łodzie odpływają codziennie.")], None)],
    ]);
    let talk = Talk::new().with_agents(&work);
    let mut app = talk.read();
    ready(&mut app);
    make(&mut app);
    select(&mut app);
    app.press("Translate the captions");
    app.press("Translate");
    select(&mut app);
    app.until("the translation", |app| {
        polish(app).as_array().is_some_and(|it| it.len() == 2)
    });
    app.press("Remove fillers");
    app.until("no filler", |app| count(app) == 11);
    select(&mut app);
    assert!(!app.says("1 original changed"));

    let (from, to) = (word(&mut app, 8), word(&mut app, 9));
    app.drag(from, to, "");
    app.press("Cut the selected words");
    app.until("the cut", |app| count(app) == 9);
    select(&mut app);
    app.until("the mark", |app| app.says("1 original changed"));
    app.picture("original-cut");
    app.press("Export");
    pick(&mut app, "Subtitles file, None", ".srt");
    assert!(app.says("One card of the Polish captions isn't up to date."));
    app.picture("original-cut-export");
    app.key("escape");

    select(&mut app);
    app.press("Translate the open cards");
    app.until("the new translation", |app| {
        polish(app)[1]["text"] == "Łodzie odpływają codziennie."
    });
    assert_eq!(polish(&mut app)[0]["text"], FIRST);
    assert!(!app.says("1 original changed"));
}

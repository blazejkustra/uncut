//! Captions in another language: the agent translates them in parts, and an export writes them.

use std::fs;
use std::process::Command;

use crate::support::projects::{clip, transcribed, video};
use crate::support::read_project;
use crate::support::talk::{Talk, call};
use serde_json::{Value, json};

const SENTENCES: usize = 65;

fn cards(sentences: std::ops::Range<usize>) -> Vec<Value> {
    let card =
        |at: usize| json!({ "card": format!("w{}", at * 3), "text": format!("Satz Nummer {at}.") });
    sentences.map(card).collect()
}

fn translate(more: Value) -> Value {
    let mut asked = json!({ "language": "de" });
    let more = more.as_object().unwrap().clone();
    asked.as_object_mut().unwrap().extend(more);
    call("captions_translate", asked)
}

/// A take of a talk, three words a sentence and a word a second.
fn put_talk(talk: &mut Talk, sentences: usize) {
    let file = talk.server.work().join("Footage/take.mp4");
    clip(&file, "blue");
    let words: Vec<_> = (0..sentences)
        .map(|at| format!("Sentence number {at}."))
        .collect();
    transcribed(&talk.film, &file, &words.join(" "));
    let frames = sentences * 90;
    let mut media = video("take", &file);
    media["probe"]["frames"] = frames.into();
    let item =
        json!({ "id": "talk", "type": "clip", "media": "take", "in": 0, "duration": frames });
    let ops = json!([
        { "op": "add_media", "media": media },
        { "op": "insert_item", "track": "main", "item": item },
    ]);
    talk.client.ok("project.edit", json!({ "ops": ops }));
}

fn captions(project: &Value) -> Value {
    let tracks = project["tracks"].as_array().unwrap().iter();
    let mut items = tracks.flat_map(|track| track["items"].as_array().unwrap());
    items
        .find(|item| item["type"] == "captions")
        .unwrap()
        .clone()
}

#[test]
fn the_agent_translates_in_parts_and_again_what_changed() {
    let mut wrong = cards(0..59);
    wrong.push(json!({ "card": "w4", "text": "Nirgends" }));
    let first = [
        call("captions_make", json!({ "media": "take" })),
        translate(json!({})),
        translate(json!({ "cards": wrong })),
        translate(json!({ "cards": cards(0..59) })),
        translate(json!({ "cards": cards(0..60), "show": "instead" })),
        translate(json!({ "cards": cards(60..65), "show": "instead" })),
    ];
    let again = json!([{ "card": "w3", "text": "Etwas ganz anderes." }]);
    let second = [translate(json!({})), translate(json!({ "cards": again }))];
    let mut talk = Talk::new(&json!([first, second]), &[]);
    put_talk(&mut talk, SENTENCES);
    let turn = talk.turn(
        &json!({ "prompt": "German captions", "access": "auto" }),
        true,
    );
    let answers = talk.answers();
    let asked = answers[1].expect_ok().json();
    assert_eq!(asked["left"], SENTENCES);
    assert_eq!(asked["cards"].as_array().unwrap().len(), 60);
    let card = &asked["cards"][1];
    assert_eq!(
        (&card["card"], &card["text"]),
        (&json!("w3"), &json!("Sentence number 1."))
    );
    answers[2].expect_refused("no card w4");
    answers[3].expect_refused("missing: w177");
    let half = answers[4].expect_ok().json();
    assert_eq!(
        (&half["left"], &half["translated"]),
        (&json!(5), &json!(60))
    );
    let done = answers[5].expect_ok().json();
    assert_eq!(done["left"], 0);
    let lines = turn["edits"].as_array().unwrap();
    assert_eq!(lines.len(), 3, "{turn}");
    let made = captions(&read_project(&talk.film));
    assert_eq!(made["shown"], json!(["de"]));
    let translated = made["translations"][0]["cards"].as_array().unwrap();
    assert_eq!(translated.len(), SENTENCES);

    let fixed = json!([{ "word": 4, "text": "entirely" }]);
    let fix = json!({ "op": "update_item", "item": made["id"], "set": { "edits": fixed } });
    talk.client.ok("project.edit", json!({ "ops": [fix] }));
    talk.turn(&json!({ "prompt": "Once more", "access": "auto" }), true);
    let answers = talk.answers();
    let changed = answers[6].expect_ok().json();
    let [card] = changed["cards"].as_array().unwrap().as_slice() else {
        panic!("{changed}");
    };
    assert_eq!(card["text"], "Sentence entirely 1.");
    assert_eq!(
        (&card["changed"], &card["translation"]),
        (&json!(true), &json!("Satz Nummer 1."))
    );
    assert_eq!(answers[7].expect_ok().json()["left"], 0);
}

#[test]
fn an_export_writes_a_file_and_a_track_for_each_language() {
    let steps = [
        call("captions_make", json!({ "media": "take" })),
        translate(json!({ "cards": cards(0..2) })),
    ];
    let mut talk = Talk::new(&json!([steps]), &[]);
    put_talk(&mut talk, 2);
    talk.turn(
        &json!({ "prompt": "German subtitles", "access": "auto" }),
        true,
    );
    talk.answers()[1].expect_ok();
    let made = captions(&read_project(&talk.film));
    let known = json!({ "op": "update_item", "item": made["id"], "set": { "language": "en" } });
    talk.client.ok("project.edit", json!({ "ops": [known] }));

    let output = talk.server.work().join("film.mp4");
    let subtitles = json!({ "file": "srt", "track": true, "languages": ["spoken", "de"] });
    let mut asked = json!({
        "output": output, "quality": "draft", "loudness": "off", "burnCaptions": false,
        "range": { "from": 0, "to": 45 }, "subtitles": subtitles,
    });
    let jobs = talk.client.request("export.jobs", json!({}));
    talk.client.ok("export.start", asked.clone());
    let is_over = |jobs: &Value| jobs[0].get("finishedAt").is_some();
    let job = talk.client.event_where(jobs, is_over)[0].take();
    assert_eq!(job["phase"], "done", "{job}");
    let side = |code: &str| output.with_file_name(format!("film.{code}.srt"));
    assert_eq!(job["subtitlesFile"], json!(side("en")));
    assert_eq!(job["moreSubtitlesFiles"], json!([side("de")]));
    let text = |code: &str| fs::read_to_string(side(code)).unwrap();
    assert!(text("en").contains("Sentence number"), "{}", text("en"));
    assert!(text("de").contains("Satz Nummer"), "{}", text("de"));
    let probe = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "s", "-show_entries"])
        .args(["stream=codec_name:stream_tags=language", "-of", "csv=p=0"])
        .arg(&output)
        .output();
    let probe = String::from_utf8(probe.unwrap().stdout).unwrap();
    assert_eq!(probe.trim(), "mov_text,eng\nmov_text,ger");

    asked["subtitles"]["languages"] = json!(["spoken", "fr"]);
    asked["overwrite"] = true.into();
    let refused = talk.client.error("export.start", asked);
    assert_eq!(
        refused["message"],
        "The captions have no translation to French yet."
    );
}

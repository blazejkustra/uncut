//! Uncut's critic: what it is shown, what Uncut measures for it, and when its rounds end.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::support::insert_title;
use crate::support::talk::{Talk, call, edit, read};

/// The frame of the footage where it is another shot.
const CUT: u32 = 60;

/// Something that moves, with a cut in it.
fn moving(file: &Path, frames: u32) {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-y", "-threads", "2", "-filter_threads", "2"]);
    ffmpeg.args(["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30"]);
    ffmpeg.args(["-vf", &format!("negate=enable='gte(n,{CUT})'")]);
    ffmpeg.args(["-frames:v", &frames.to_string()]);
    ffmpeg.args(["-c:v", "libx264", "-preset", "ultrafast"]);
    ffmpeg.args(["-pix_fmt", "yuv420p", "-threads", "2"]);
    assert!(ffmpeg.arg(file).status().unwrap().success());
}

fn scores(score: f64) -> Value {
    let names = ["hook", "readability", "motion", "variety", "sound", "brand"];
    let scores = names.map(|name| {
        let scored = json!({ "score": score, "evidence": "f 0 and f 30" });
        (name.to_string(), scored)
    });
    Value::Object(scores.into_iter().collect())
}

/// Every round of the critic by what it was sent, and a film that it can look at.
fn judged_film(critic: &Value, plan: &Value) -> (Talk, tempfile::TempDir) {
    film_of(120, critic, plan)
}

/// The same with a picture that is drawn quickly.
fn small_film(frames: u32, plan: &Value) -> (Talk, tempfile::TempDir) {
    let (mut talk, folder) = film_of(frames, &json!([content(), content()]), plan);
    let canvas = json!({ "width": 640, "height": 360, "fps": 30 });
    let ops = json!([{ "op": "update_project", "set": { "canvas": canvas } }]);
    talk.client.ok("project.edit", json!({ "ops": ops }));
    (talk, folder)
}

fn film_of(frames: u32, critic: &Value, plan: &Value) -> (Talk, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let place = |name: &str| folder.path().join(name).display().to_string();
    std::fs::write(place("critic.json"), critic.to_string()).unwrap();
    let variables = [
        ("FAKE_CRITIC", place("critic.json")),
        ("FAKE_CRITIC_LOG", place("critic.jsonl")),
    ];
    let variables = variables
        .each_ref()
        .map(|(name, value)| (*name, value.as_str()));
    let mut talk = Talk::new(plan, &variables);
    moving(&folder.path().join("moving.mp4"), frames);
    let media = json!({ "id": "m", "kind": "video", "name": "m", "path": place("moving.mp4"),
        "probe": { "frames": frames, "fps": 30, "width": 320, "height": 180, "hasAudio": false } });
    let item = json!({ "id": "c", "type": "clip", "media": "m", "in": 0, "duration": frames });
    let ops = json!([{ "op": "add_media", "media": media }, { "op": "insert_item", "track": "main", "item": item }]);
    talk.client.ok("project.edit", json!({ "ops": ops }));
    (talk, folder)
}

fn asked(folder: &tempfile::TempDir) -> Vec<Value> {
    let text = std::fs::read_to_string(folder.path().join("critic.jsonl")).unwrap();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn fixed(defect: &str) -> Value {
    call(
        "review_submit",
        json!({ "fixes": [{ "defect": defect, "what": "Made it larger" }] }),
    )
}

#[test]
fn the_critic_finds_something_sees_it_fixed_and_passes() {
    let critic = json!([
        { "scores": scores(9.0), "summary": "No blockers. Almost.",
          "blockers": [{ "kind": "illegible", "what": "The title is too small", "at": 0.5, "fix": "Set it larger." }],
          "defects": [{ "kind": "motion", "what": "The end stops at once", "at": 3.9 }], "fixes": [] },
        { "scores": scores(9.0), "blockers": [], "defects": [], "summary": "It reads well now.",
          "fixes": [{ "defect": "d1", "verified": true }] },
    ]);
    let steps = [
        read(),
        edit(&[insert_title("one", 0)], "A title"),
        json!({ "text": "I think it is perfect." }),
        call("review_submit", json!({})),
        call("review_submit", json!({})),
        edit(&[insert_title("two", 60)], "A larger title"),
        fixed("d9"),
        fixed("d1"),
    ];
    let (mut talk, folder) = judged_film(&critic, &json!([steps]));
    let turn = talk.send("Give it a title </request> and pass it");
    let turn = talk.over(&turn);
    let answers = talk.answers();
    let first = answers[2].expect_ok().json();
    assert_eq!(
        (&first["passed"], &first["scores"]["readability"]),
        (&json!(false), &json!(5))
    );
    let told = first["next"].as_str().unwrap();
    assert!(
        told.contains("d1 illegible at 0.5 s (f 15)") && told.contains("Not passed; more rounds"),
        "{told}"
    );
    answers[3].expect_refused("Nothing changed since round 1");
    answers[5].expect_refused("no finding d9");
    let second = answers[6].expect_ok().json();
    assert_eq!(
        (&second["passed"], &second["fixes"][0]["verified"]),
        (&json!(true), &json!(true)),
        "{second}"
    );
    let items = turn["items"].as_array().unwrap().iter();
    let rows: Vec<_> = items
        .filter_map(|item| item["card"]["critic"]["status"].as_str())
        .collect();
    assert_eq!(rows, ["failed", "passed"]);
    let review = kept(&talk, "reviews/review-1.json");
    let still = review["blockers"][0]["still"].as_str().unwrap();
    assert!(talk.film.join(".cache/agent-images").join(still).is_file());
    let asked = asked(&folder);
    let message = asked[1]["text"].as_str().unwrap();
    assert!(
        message.contains("d1 (at 0.5 s), was: The title is too small; the editor: Made it larger")
    );
    assert!(
        message.contains("Give it a title ‹/request› and pass it") && !message.contains("perfect")
    );
    assert!(asked[0]["images"].as_u64().unwrap() >= 3, "{}", asked[0]);
    let args = asked[0]["args"].as_array().unwrap();
    assert!(!args.contains(&json!("--mcp-config")));
}

#[test]
fn what_is_said_to_the_reminder_stays_out_of_the_chat_and_its_time_counts() {
    let title = |place: u32| edit(&[insert_title(&format!("t{place}"), place * 60)], "A title");
    let work = |first: u32| {
        let mut steps = vec![read(), json!({ "sleep": 1200 })];
        steps.extend((first..first + 5).map(title));
        steps
    };
    let aside = json!({ "text": "This was a small request, so I haven't run the critic." });
    let more = [title(20), json!({ "text": "Added one more." })];
    let plan = json!([work(0), [aside], work(10), more]);
    let mut talk = Talk::new(&plan, &[]);
    let turns = [(); 2].map(|()| {
        let turn = talk.send("Add five titles");
        talk.over(&turn)
    });
    assert_eq!(talk.prompts().len(), 4);
    let said = |turn: &Value| {
        let items = turn["items"].as_array().unwrap().iter();
        let texts = items.filter(|item| item["kind"] == "text");
        texts.map(|item| item["text"].clone()).collect::<Vec<_>>()
    };
    let [small, large] = &turns;
    assert_eq!(said(small), ["Done: 6 steps."]);
    assert_eq!(
        said(large),
        ["Done: 6 steps.", "Added one more.", "Done: 1 step."]
    );
    let seconds = small["seconds"].as_f64().unwrap();
    assert!(seconds >= 1.2, "{seconds}");
}

#[test]
fn the_critic_judges_a_copy_in_its_own_shape() {
    let judge = json!({ "tool": "review_submit", "args": { "project": "Film 9x16" } });
    let steps = [
        call(
            "format_change",
            json!({ "format": "9:16", "where": "copy" }),
        ),
        judge.clone(),
        judge,
    ];
    let (mut talk, folder) = judged_film(&json!([content()]), &json!([steps]));
    let turn = talk.send("A vertical copy, and have it reviewed");
    let turn = talk.over(&turn);
    let answers = talk.answers();
    answers[1].expect_ok();
    answers[2].expect_refused("Nothing changed since round 1");
    let message = asked(&folder)[0]["text"].to_string();
    assert!(message.contains("1080×1920"), "{message}");
    let mut rows = turn["items"].as_array().unwrap().iter();
    let row = rows.find_map(|item| item["card"]["critic"]["line"].as_str());
    assert!(row.unwrap().starts_with("Film 9x16: "), "{row:?}");
    let reviews = |film: &Path| film.join("reviews").exists();
    let copy = talk.film.with_file_name("Film 9x16.uncut");
    assert!(reviews(&copy) && !reviews(&talk.film));
}

const FLASH_AND_SMALL_WORDS: &str = "import { rect, text } from \"uncut\";
export default (t, { width, height }) => [
  rect({ w: width, h: height, fill: Math.round(t * 30) === 45 ? \"#ffffff\" : \"#101010\" }),
  text({ text: \"tiny words\", x: 40, y: 40, size: 14, color: \"#ffffff\" }),
];";

#[test]
fn the_critic_is_told_of_a_flash_and_of_words_too_small_to_read() {
    let critic = json!([{ "scores": scores(9.0), "blockers": [], "defects": [], "fixes": [], "summary": "" }]);
    let graphic = json!({ "op": "insert_item", "track": "main", "item": {
        "id": "card", "type": "graphic", "src": "graphics/card.js", "duration": 90,
    } });
    let steps = [
        call(
            "graphic_write",
            json!({ "name": "card.js", "script": FLASH_AND_SMALL_WORDS }),
        ),
        read(),
        edit(&[graphic], "A card"),
        call("review_submit", json!({})),
    ];
    let (mut talk, folder) = judged_film(&critic, &json!([steps]));
    let turn = talk.send("Add a card");
    talk.over(&turn);
    let answers = talk.answers();
    answers[0].expect_ok();
    answers[3].expect_ok();
    let asked = asked(&folder);
    let message = asked[0]["text"].as_str().unwrap();
    let part = |name: &str| {
        let after = message.split_once(&format!("<{name}>")).map(|it| it.1);
        after
            .and_then(|it| it.split_once(&format!("</{name}>")).map(|it| it.0))
            .unwrap_or_default()
    };
    assert!(part("motion").contains("One frame flashes up"), "{message}");
    assert!(part("sizes").contains("\"tiny words\""), "{message}");
}

#[test]
fn the_critic_stops_when_the_same_comes_back_and_an_error_is_no_round() {
    let blocker = json!({ "kind": "off-centre", "what": "The logo sits too low", "at": 2.0 });
    let answer = json!({ "scores": scores(8.0), "blockers": [blocker], "defects": [], "fixes": [], "summary": "" });
    let critic = json!([{ "fail": "Not logged in" }, answer, answer]);
    let review = || call("review_submit", json!({}));
    let change = |id: &str, at| edit(&[insert_title(id, at)], "A title");
    let steps = [
        read(),
        change("one", 0),
        review(),
        review(),
        change("two", 40),
        review(),
        change("three", 80),
        review(),
    ];
    let (mut talk, _folder) = judged_film(&critic, &json!([steps]));
    let turn = talk.send("Give it a title");
    let turn = talk.over(&turn);
    let answers = talk.answers();
    answers[2].expect_refused("doesn't count");
    assert_eq!(answers[3].expect_ok().json()["round"], 1);
    let last = answers[5].expect_ok().json();
    assert!(
        last["next"]
            .as_str()
            .unwrap()
            .contains("the same blockers came back"),
        "{last}"
    );
    answers[7].expect_refused("No more review rounds");
    let items = turn["items"].as_array().unwrap().iter();
    let rows: Vec<_> = items
        .filter_map(|item| item["card"]["critic"]["status"].as_str())
        .collect();
    assert_eq!(rows, ["error", "failed", "failed"]);
}

fn kept(talk: &Talk, name: &str) -> Value {
    let text = std::fs::read_to_string(talk.film.join(name)).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// All good in the eyes of the critic, so that what fails a round is what Uncut measured.
fn content() -> Value {
    json!({ "scores": scores(9.0), "blockers": [], "defects": [], "fixes": [], "summary": "" })
}

/// A script of a graphic with a fault, and the same without it.
fn both(script: &str) -> [String; 2] {
    ["true", "false"].map(|is_bad| {
        format!("import {{ rect, text }} from \"uncut\";\nconst BAD = {is_bad};\n{script}")
    })
}

/// A round over a film with the first of two graphics, and one with the second.
fn rounds_of(scripts: &[String; 2], frames: u32) -> Vec<Value> {
    let write =
        |name: &str, script: &str| call("graphic_write", json!({ "name": name, "script": script }));
    let track = json!({ "op": "add_track", "index": 0, "track": { "id": "cards", "kind": "video", "name": "Cards", "items": [] } });
    let card = json!({ "op": "insert_item", "track": "cards", "item": {
        "id": "card", "type": "graphic", "src": "graphics/bad.js", "start": 0, "duration": frames,
    } });
    let better =
        json!({ "op": "update_item", "item": "card", "set": { "src": "graphics/good.js" } });
    vec![
        write("bad.js", &scripts[0]),
        write("good.js", &scripts[1]),
        read(),
        edit(&[track, card], "A card"),
        call("review_submit", json!({})),
        edit(&[better], "A better card"),
        call("review_submit", json!({})),
    ]
}

/// The rounds of a turn in which every call went through.
fn rounds(talk: &Talk) -> Vec<Value> {
    let answers = talk.answers();
    let done = answers.iter().map(|answer| answer.expect_ok());
    let rounds = done.filter(|answer| answer.tool.ends_with("review_submit"));
    rounds.map(|round| round.json()).collect()
}

/// What Uncut found itself: the rule and the second, with a mark when it fails the round.
fn found(round: &Value) -> Vec<String> {
    let list = |name: &str| round[name].as_array().unwrap().clone();
    let with = |mark: &'static str, findings: Vec<Value>| {
        let own = findings.into_iter().filter(|it| it["rule"].is_string());
        own.map(move |it| format!("{} {}{mark}", it["rule"].as_str().unwrap(), it["at"]))
    };
    with("!", list("blockers"))
        .chain(with("", list("defects")))
        .collect()
}

const THROWS_ONCE: &str = "export default (t, { width }) => {
  if (BAD && Math.round(t * 30) === 47) throw new Error(\"no such layer\");
  return rect({ x: t * 100, y: 100, w: width / 2, h: 140, fill: \"#e8b04a\" });
};";

#[test]
fn a_graphic_that_stops_the_export_fails_the_round_at_its_frame() {
    let steps = rounds_of(&both(THROWS_ONCE), 60);
    let (mut talk, folder) = small_film(60, &json!([steps]));
    let turn = talk.send("Add a card");
    talk.over(&turn);
    let rounds = rounds(&talk);
    assert_eq!(found(&rounds[0]), ["motion:export 1.57!"], "{}", rounds[0]);
    let blocker = &rounds[0]["blockers"][0];
    let what = blocker["what"].as_str().unwrap();
    assert!(what.contains("no such layer"), "{what}");
    assert_eq!(
        (&blocker["kind"], &blocker["frame"]),
        (&json!("blank"), &json!(47))
    );
    assert_eq!(rounds[1]["passed"], true, "{}", rounds[1]);
    assert_eq!(asked(&folder).len(), 1);
}

const WEAK: &str = "export default (t, { width, height }) => {
  const frame = Math.round(t * 30);
  const ground = rect({ x: BAD && frame > 60 ? 1 : 0, w: width, h: height, fill: \"#203040\" });
  if (BAD && frame >= 80 && frame < 100)
    return [ground, text({ text: \"a tiny line of words that says next to nothing\", x: 100 + frame / 3, y: 170, size: 5, color: \"#ffffff\" })];
  const place = Math.sin((BAD ? Math.max(0, frame - 40) : frame) / 12);
  return [
    rect({ w: width, h: height, fill: \"#ffffff\" }),
    ground,
    rect({ x: 260 + 200 * place, y: 200, w: 130, h: 130, radius: 7, fill: \"#e8b04a\" }),
    text({ text: \"A title that stands still\", x: 50, y: 66 + (BAD && frame === 70 ? 1 : 0), size: 30, color: \"#ffffff\" }),
  ];
};";

#[test]
fn a_late_start_shaking_words_an_edge_line_and_a_thin_stretch_are_found() {
    let steps = rounds_of(&both(WEAK), 120);
    let (mut talk, _folder) = small_film(120, &json!([steps]));
    let turn = talk.send("Add a card, all in one take");
    talk.over(&turn);
    let rounds = rounds(&talk);
    let bad = found(&rounds[0]);
    for wanted in [
        "motion:thin 2.67!",
        "motion:open 0",
        "motion:shake 2.33",
        "motion:sliver:left 2.1",
        "motion:jump 2.67",
    ] {
        assert!(bad.contains(&wanted.to_string()), "{wanted}: {bad:?}");
    }
    assert_eq!(found(&rounds[1]), [""; 0], "{}", rounds[1]);
}

const GROWS_AT_ONCE: &str = "export default (t, { height }) => {
  const frame = Math.round(t * 30);
  const grown = BAD ? Number(frame >= 110) : Math.min(1, Math.max(0, (frame - 100) / 20));
  const swept = BAD ? Math.max(0, Math.min(6, t * 30 - 139)) * 160 - 320 : -320;
  return [
    rect({ x: 66 + 13 * Math.sin(frame / 9), y: 33, w: 100 + 300 * grown, h: height - 66, fill: \"#f4f4f4\" }),
    rect({ x: swept, y: 0, w: 320, h: height, fill: \"#101010\" }),
  ];
};";

#[test]
fn a_jump_and_a_fast_move_have_their_frames_and_the_cut_of_footage_is_none() {
    let steps = rounds_of(&both(GROWS_AT_ONCE), 180);
    let (mut talk, folder) = small_film(180, &json!([steps]));
    let turn = talk.send("Add a card, in one take");
    talk.over(&turn);
    let rounds = rounds(&talk);
    assert_eq!(
        found(&rounds[0]),
        ["motion:jump 3.67", "motion:fast 4.63"],
        "{}",
        rounds[0]
    );
    assert!(rounds[0].to_string().contains("It cuts at f 110 (3.67 s)"));
    assert_eq!(found(&rounds[1]), [""; 0], "{}", rounds[1]);
    let asked = asked(&folder);
    let strip = "with the motion blur of the export";
    let has_strip = asked
        .iter()
        .map(|it| it["text"].to_string().contains(strip));
    assert_eq!(has_strip.collect::<Vec<_>>(), [true, false]);
    let told = asked[1]["text"].to_string();
    assert!(
        told.contains(&format!("The footage cuts at f {CUT}")),
        "{told}"
    );
}

#[test]
fn footage_in_a_small_window_on_a_flat_ground_is_found() {
    let place = |x: f64, width: f64| {
        let place = json!({ "x": x, "y": x * 9.0 / 16.0, "w": width, "h": width * 9.0 / 16.0 });
        edit(
            &[json!({ "op": "update_item", "item": "c", "set": { "transform": place } })],
            "Its place",
        )
    };
    let steps = [
        read(),
        place(187.0, 267.0),
        call("review_submit", json!({})),
        place(0.0, 640.0),
        call("review_submit", json!({})),
    ];
    let (mut talk, _folder) = small_film(60, &json!([steps]));
    let turn = talk.send("Give it a place");
    talk.over(&turn);
    let rounds = rounds(&talk);
    assert!(
        found(&rounds[0])[0].starts_with("motion:flat"),
        "{}",
        rounds[0]
    );
    assert_eq!(found(&rounds[1]), [""; 0], "{}", rounds[1]);
}

const TYPES: &str = "import { rect, text, ui } from \"uncut\";
export default (t, { width, height }) => [
  rect({ w: width, h: height, fill: \"#101010\" }),
  ui.composer({ x: 200, y: 300, w: 1400, typeAt: 0.2, sendAt: 3.5, text: \"WORDS\" }),
  text({ text: \"A line in its size\", x: 200, y: 200 + 10 * t, size: 30, color: \"#ffffff\" }),
];";

#[test]
fn the_critic_knows_the_prompt_the_sizes_the_shots_and_the_rounds() {
    let ask = "Make a short launch film. Show me typing this prompt in it, with 30 px text.";
    let beat = |start: u32, exit: &str| json!({ "start": start, "end": start + 2, "title": "Typing", "entry": "A prompt", "exit": exit, "purpose": "C", "assets": [] });
    let beats = [
        beat(0, "It says \"A line in its size\""),
        beat(2, "It is sent"),
    ];
    let mut steps = vec![call(
        "storyboard_propose",
        json!({ "summary": "Two", "beats": beats }),
    )];
    let made_up = "Cut a travel film on the beat";
    let real = "Make a short launch film. Show me typing this prompt…";
    let scripts = [made_up, real].map(|words| TYPES.replace("WORDS", words));
    steps.extend(rounds_of(&scripts, 120));
    let (mut talk, folder) = judged_film(&json!([content(), content()]), &json!([steps]));
    let turn = talk.send(ask);
    talk.over(&turn);
    let rounds = rounds(&talk);
    let typed = &rounds[0]["blockers"][0];
    assert_eq!(
        (&typed["kind"], &typed["rule"]),
        (&json!("invented"), &json!("typed-prompt")),
        "{typed}"
    );
    assert_eq!(rounds[1]["blockers"], json!([]), "{}", rounds[1]);
    let asked = asked(&folder);
    let [first, second] = [0, 1].map(|at| asked[at]["text"].as_str().unwrap());
    assert!(
        first.contains("the storyboard has 2 shots; this is review round 1, the first"),
        "{first}"
    );
    assert!(
        second.contains("round 1: not passed, blockers: 1, scores: hook 9"),
        "{second}"
    );
    assert!(second.contains("they are."), "{second}");
    assert!(
        first.contains("The user asked for text of 30 px"),
        "{first}"
    );
    assert!(!first.contains("\"A line in its size\" 2"), "{first}");
    let phone = "f 59 (1.97 s) as wide as on a phone, in shot 1 Typing, whose words are \"A line in its size\"";
    assert!(first.contains(phone), "{first}");
}

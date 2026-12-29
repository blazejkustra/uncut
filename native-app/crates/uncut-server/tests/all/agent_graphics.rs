//! Agents that write graphics, look at them and change their parts, on the real renderer.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::support::read_project;
use crate::support::talk::{Answered, Talk, call, edit, read};
use serde_json::{Value, json};

const PAGE: &str = include_str!("../../../uncut-agent/assets/docs/graphics.txt");
const CARD: &str = r##"import { rect, text } from "uncut";
export const props = { title: "Hello" };
export default function render(t, { width, height, props }) {
  return [
    rect({ id: "back", name: "Back", at: 0.5, w: width, h: height, fill: "#204060" }),
    text({ id: "title", name: "Title", at: 0.4, x: 40, y: 40, text: props.title, size: 60 }),
  ];
}
"##;

fn write(name: &str, script: &str) -> Value {
    call("graphic_write", json!({ "name": name, "script": script }))
}

fn on_the_timeline(id: &str, file: &str) -> Value {
    json!({ "op": "insert_item", "track": "main", "item": {
        "id": id, "type": "graphic", "src": format!("graphics/{file}"), "duration": 90,
    } })
}

fn canvas() -> Value {
    json!({ "op": "update_project", "set": { "canvas": { "width": 640, "height": 360, "fps": 30 } } })
}

fn graphics_of(film: &Path) -> Vec<String> {
    let files = fs::read_dir(film.join("graphics")).into_iter().flatten();
    let mut names: Vec<_> = files
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn played(steps: &[Value]) -> (Talk, Value, Vec<Answered>) {
    let mut talk = Talk::new(&json!([steps]), &[]);
    let turn = talk.turn(
        &json!({ "prompt": "Make a graphic", "access": "auto" }),
        true,
    );
    assert_eq!(turn["status"], "done", "{turn}");
    let answers = talk.answers();
    assert_eq!(answers.len(), steps.len());
    (talk, turn, answers)
}

/// The scripts of a page, in the order they stand there.
fn scripts(page: &str) -> Vec<&str> {
    let blocks = page.split("```js\n").skip(1);
    blocks
        .map(|block| block.split("```").next().unwrap())
        .collect()
}

#[test]
fn the_examples_of_the_page_run_as_written() {
    let scripts = scripts(PAGE);
    assert!(scripts.len() >= 3, "{} examples", scripts.len());
    let mut steps = vec![read(), edit(&[canvas()], "A small canvas")];
    let names: Vec<_> = (0..scripts.len())
        .map(|at| format!("example-{at}.js"))
        .collect();
    let written = names.iter().zip(&scripts);
    steps.extend(written.map(|(name, script)| write(name, script)));
    steps.push(read());
    let inserted = names.iter().enumerate();
    let inserted: Vec<_> = inserted
        .map(|(at, name)| on_the_timeline(&format!("item-{at}"), name))
        .collect();
    steps.push(edit(&inserted, "Show them"));
    let frames: Vec<_> = (0..scripts.len()).map(|at| at * 90 + 60).collect();
    steps.push(call(
        "render_frames",
        json!({ "frames": frames, "sheet": false }),
    ));
    let (talk, _, answers) = played(&steps);
    for answer in &answers {
        answer.expect_ok();
    }
    let looked = answers.last().unwrap();
    assert_eq!(looked.pictures.len(), scripts.len());
    assert!(!looked.text.contains("isn't drawn"), "{}", looked.text);
    assert_eq!(graphics_of(&talk.film), names);
}

/// The one-line examples of the page, each in a graphic of its own.
#[test]
fn the_idioms_of_the_page_run() {
    let head = r##"import * as uncut from "uncut";
const { arc, column, group, mix, path, progress, rect, spring, text, ease, formatNumber } = uncut;
export default function render(t, { width, height, duration }) {
  const [a, b, p, y, d, fill, color, value] = [0.1, 0.6, progress(t, 0, 1), 20, "M0 0L90 90", "#fff", "#fff", 90];
"##;
    let bodies = [
        r#"const q = spring(t - 0.2) * (1 - progress(t, duration - 0.4, 0.4)); return text({ text: "A", opacity: q, y: y + 40 * (1 - q) });"#,
        r#"return [1, 2].map((item, i) => { const q = progress(t, 0.2 + 0.08 * i, 0.5, ease.out); return text({ text: String(item), x: 60 * i, opacity: q }); });"#,
        r#"return text({ text: "Words come in", words: (i) => { const q = progress(t, 0.06 * i, 0.5, ease.out); return { opacity: q, y: 20 * (1 - q) }; } });"#,
        r#"return group({ w: 300, h: 60, clip: true }, [text({ text: "Up", y: 60 * (1 - p) })]);"#,
        r#"return text({ text: formatNumber(value * progress(t, 0.3, 1.2, ease.out)) });"#,
        r#"return arc({ x: width / 2, y: height / 2, r: 300, inner: 180, from: 360 * a, to: 360 * b * p, radius: 12, fill });"#,
        r#"return path({ d, stroke: { width: 6, color }, trim: [0, p] });"#,
        r#"return rect({ w: 90, h: 40, fill, scale: 1 - 0.06 * progress(t, 2, 0.1) + 0.06 * progress(t, 2.1, 0.2) });"#,
        r##"return column({ padding: [40, 32], gap: 12, radius: 28, fill: "#ffffff", shadow: { y: 18, blur: 48, color: "#00000047" } }, [text({ text: "Soft", color: "#000" })]);"##,
        r#"return rect({ w: 90, h: 40, fill, x: width / 2, y: height / 2, anchor: "center" });"#,
    ];
    let named = bodies.iter().enumerate();
    let steps: Vec<_> = named
        .map(|(at, body)| write(&format!("idiom-{at}.js"), &format!("{head}  {body}\n}}\n")))
        .collect();
    let (_, _, answers) = played(&steps);
    for answer in &answers {
        answer.expect_ok();
    }
}

#[test]
fn a_graphic_that_cant_be_drawn_is_never_kept() {
    let broken = [
        ("syntax.js", "export default function render( {"),
        (
            "random.js",
            "import { rect } from \"uncut\";\nexport default () => rect({ w: Math.random() * 90, h: 9, fill: \"#fff\" });",
        ),
        (
            "field.js",
            "import { rect } from \"uncut\";\nexport default () => rect({ w: 9, h: 9, colour: \"#fff\" });",
        ),
        (
            "late.js",
            "import { rect } from \"uncut\";\nexport default (t) => rect({ w: t > 2 ? NaN : 9, h: 9, fill: \"#fff\" });",
        ),
        (
            "import.js",
            "import fs from \"fs\";\nexport default () => [];",
        ),
        (
            "out.js",
            "import { a } from \"../project.js\";\nexport default () => a;",
        ),
        (
            "away.js",
            "import { image } from \"uncut\";\nexport default () => image({ src: \"../project.json\", w: 9, h: 9 });",
        ),
        (
            "network.js",
            "export default () => { fetch(\"https://example.com\"); return []; };",
        ),
        ("endless.js", "export default () => { while (true) {} };"),
    ];
    let steps: Vec<_> = broken
        .iter()
        .map(|(name, script)| write(name, script))
        .collect();
    let (talk, turn, answers) = played(&steps);
    for (answer, (name, _)) in answers.iter().zip(&broken) {
        assert!(answer.is_refused, "{name}: {}", answer.text);
        let start = format!("Nothing was written: graphics/{name} can't be drawn.");
        assert!(answer.text.starts_with(&start), "{name}: {}", answer.text);
    }
    assert_eq!(graphics_of(&talk.film), Vec::<String>::new());
    assert!(turn.get("graphics").is_none(), "{turn}");
}

#[test]
fn graphics_go_only_into_their_own_folder_and_never_over_another() {
    let steps = [
        write("card.js", CARD),
        write("card.js", CARD),
        write("../card.js", CARD),
        write("a/card.js", CARD),
        write(".card.js", CARD),
        write("card.html", CARD),
        write("card", CARD),
        write("empty.js", " "),
        write("large.js", &" ".repeat(256 * 1024 + 1)),
        call(
            "graphic_write",
            json!({ "from": "card.js", "edits": [{ "old": "Hello", "new": "Bye" }] }),
        ),
        call(
            "graphic_write",
            json!({ "from": "card.js", "edits": [{ "old": "nothing", "new": "" }] }),
        ),
        call(
            "graphic_write",
            json!({ "from": "card.js", "edits": [{ "old": "t", "new": "" }] }),
        ),
        call(
            "graphic_write",
            json!({ "from": "../project.json", "edits": [{ "old": "a", "new": "" }] }),
        ),
        call(
            "graphic_write",
            json!({ "from": "nothing.js", "edits": [{ "old": "a", "new": "" }] }),
        ),
        call(
            "graphic_write",
            json!({ "from": "card.js", "script": CARD, "edits": [{ "old": "a", "new": "" }] }),
        ),
        read(),
        edit(
            &[
                on_the_timeline("one", "card.js"),
                on_the_timeline("two", "card-2.js"),
            ],
            "Use them",
        ),
    ];
    let (talk, turn, answers) = played(&steps);
    let kept: Vec<_> = answers.iter().map(|answer| !answer.is_refused).collect();
    let mut expected = vec![false; steps.len()];
    for at in [0, 9, steps.len() - 2, steps.len() - 1] {
        expected[at] = true;
    }
    assert_eq!(kept, expected, "{answers:#?}");
    assert_eq!(graphics_of(&talk.film), ["card-2.js", "card.js"]);
    let changed = fs::read_to_string(talk.film.join("graphics/card-2.js")).unwrap();
    assert!(changed.contains("\"Bye\"") && !changed.contains("\"Hello\""));
    assert_eq!(turn["graphics"], json!(["card.js", "card-2.js"]));
}

#[test]
fn a_folder_of_graphics_that_leads_away_is_left_alone() {
    let mut talk = Talk::new(&json!([[write("card.js", CARD)]]), &[]);
    let away = talk.server.work().join("away");
    fs::create_dir(&away).unwrap();
    let graphics = talk.film.join("graphics");
    fs::remove_dir(&graphics).unwrap();
    std::os::unix::fs::symlink(&away, &graphics).unwrap();
    talk.turn(&json!({ "prompt": "Write it" }), true);
    talk.answers()[0].expect_refused("outside");
    assert_eq!(fs::read_dir(&away).unwrap().count(), 0);
}

#[test]
fn an_element_is_moved_on_the_timeline_and_the_turns_undo_puts_it_back() {
    let elements = call("graphic_elements", json!({ "item": "card" }));
    let change = |edits: Value| {
        call(
            "graphic_element_edit",
            json!({ "item": "card", "baseRevision": "$rev", "edits": edits }),
        )
    };
    let steps = [
        write("card.js", CARD),
        read(),
        edit(&[canvas(), on_the_timeline("card", "card.js")], "Show it"),
        elements.clone(),
        read(),
        change(json!([{ "element": "nothing", "start": 5 }])),
        change(json!([])),
        change(json!([{ "element": "title", "start": 30, "x": 100 }])),
        elements,
        call("graphic_elements", json!({ "item": "nothing" })),
    ];
    let mut talk = Talk::new(&json!([steps, []]), &[]);
    let turn = talk.turn(&json!({ "prompt": "A card", "access": "auto" }), true);
    let answers = talk.answers();
    let title = |answer: &Answered| {
        let found = answer.expect_ok().json();
        let elements = found["elements"].as_array().unwrap();
        let named = elements.iter().find(|one| one["element"] == "title");
        named.unwrap_or_else(|| panic!("{found}")).clone()
    };
    let before = title(&answers[3]);
    assert_eq!(before["start"], 12, "{before}");
    answers[5].expect_refused("nothing");
    answers[6].expect_refused("edits must list at least one element.");
    answers[7].expect_ok();
    let after = title(&answers[8]);
    assert_eq!(after["start"], 30, "{after}");
    answers[9].expect_refused("There's no graphic item");
    let saved = read_project(&talk.film);
    talk.client
        .ok("agent.undoTurn", json!({ "turnId": turn["id"] }));
    let undone = read_project(&talk.film).to_string();
    assert!(!undone.contains("card.js"), "{undone}");
    talk.client
        .ok("agent.redoTurn", json!({ "turnId": turn["id"] }));
    assert_eq!(read_project(&talk.film), saved);
}

/// The pixels of a picture as three bytes each.
fn pixels(file: &Path) -> Vec<u8> {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg
        .args(["-v", "error", "-threads", "2", "-i"])
        .arg(file);
    ffmpeg.args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    ffmpeg.output().unwrap().stdout
}

#[test]
fn an_agent_sees_what_the_export_draws() {
    let title = json!({ "op": "insert_item", "track": "text", "item": {
        "id": "words", "type": "text", "start": 0, "duration": 60, "text": "The same picture",
        "style": { "preset": "text.title" },
    } });
    let steps = [
        write("card.js", CARD),
        read(),
        edit(
            &[canvas(), on_the_timeline("card", "card.js"), title],
            "Show it",
        ),
        call("render_frames", json!({ "frames": [30], "scale": 1 })),
        call(
            "export_video",
            json!({ "folder": "<scratch>/home/Desktop", "name": "One", "codec": "prores422hq", "from": 30, "to": 33 }),
        ),
    ];
    let mut talk = Talk::new(&json!([steps]), &[]);
    let desktop = talk.server.work().join("home/Desktop");
    fs::create_dir_all(&desktop).unwrap();
    talk.turn(&json!({ "prompt": "Show and export it" }), true);
    let answers = talk.answers();
    let seen = talk.server.work().join("seen.jpg");
    fs::write(&seen, &answers[3].expect_ok().pictures[0]).unwrap();
    answers[4].expect_ok();
    let (seen, exported) = (pixels(&seen), pixels(&desktop.join("One.mov")));
    assert_eq!(seen.len(), 640 * 360 * 3);
    assert_eq!(seen.len(), exported.len());
    let apart = seen.iter().zip(&exported);
    let apart: u64 = apart.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    let mean = apart as f64 / seen.len() as f64;
    assert!(mean < 3.0, "{mean} of 255 apart");
    let brightest = seen.iter().max().unwrap();
    assert!(*brightest > 200, "no title in the picture");
}

//! What the tools of the agents may not do, and that a turn's undo takes back what they did. What
//! they answer is compared with the TypeScript app by `judge/ts/agent-check.ts`.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::support::projects::{clip, transcribed, video};
use crate::support::talk::{Talk, call, edit, read};
use crate::support::web::{Asked, Said, Web};
use crate::support::{insert_title, read_project};
use serde_json::{Value, json};

pub(super) const KEY: &str = "sk-test-not-real-0123456789";

fn auto(prompt: &str) -> Value {
    json!({ "prompt": prompt, "access": "auto" })
}

fn bring(path: &str) -> Value {
    call("media_import", json!({ "path": path }))
}

/// Every file below a folder with its bytes, without what the app keeps for itself.
fn files_of(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let name = name.to_string_lossy();
        if name.starts_with("history.db") || name == ".cache" || name == "agent" {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            files.extend(files_of(&path));
        } else {
            files.insert(path.clone(), fs::read(&path).unwrap_or_default());
        }
    }
    files
}

#[test]
fn private_files_never_come_into_a_project() {
    let private = [
        "Other.uncut/agent/film.mp4",
        "Other.uncut/.cache/film.mp4",
        "home/.claude/film.mp4",
        "data/models/film.mp4",
    ];
    let looks = [
        "home/.ssh/key.mp4",
        "Secret/link.mp4",
        "Links/film.mp4",
        "Links/later.mp4",
    ];
    let at = |path: &&str| format!("<scratch>/{path}");
    let mut steps: Vec<_> = private.iter().map(|path| bring(&at(path))).collect();
    steps.extend(
        ["Links/film.mp4", "Links/agent", "Links/later.mp4", "Links"].map(|path| bring(&at(&path))),
    );
    let looking = |path| call("reference_frames", json!({ "path": at(path) }));
    steps.extend(looks.iter().map(looking));
    let mut talk = Talk::new(&json!([steps]), &[]);
    let work = talk.server.work();
    for path in private.iter().chain(&looks[..1]) {
        clip(&work.join(path), "red");
    }
    let links = work.join("Links");
    fs::create_dir(&links).unwrap();
    fs::create_dir(work.join("Secret")).unwrap();
    symlink(work.join(private[0]), links.join("film.mp4")).unwrap();
    symlink(work.join("Other.uncut/agent"), links.join("agent")).unwrap();
    symlink(
        work.join("Other.uncut/agent/later.mp4"),
        links.join("later.mp4"),
    )
    .unwrap();
    symlink(work.join(looks[0]), work.join("Secret/link.mp4")).unwrap();
    talk.turn(&auto("Bring these in"), false);
    for answer in talk.answers() {
        let brings_nothing = answer.is_refused || answer.json()["imported"] == json!([]);
        assert!(brings_nothing, "{}: {}", answer.tool, answer.text);
        assert!(answer.pictures.is_empty());
    }
    assert_eq!(read_project(&talk.film)["media"], json!([]));
    assert!(!talk.film.join("media/imports").exists());
}

#[test]
fn nothing_is_written_outside_the_project_without_a_yes() {
    let subtitles = |path: &str| {
        call(
            "subtitles_export",
            json!({ "path": path, "overwrite": true }),
        )
    };
    let steps = [
        read(),
        edit(&[insert_title("one", 0)], "A title"),
        subtitles("<scratch>/Away/words.srt"),
        subtitles("../words.srt"),
        subtitles("away/words.srt"),
        subtitles("kept.srt"),
        subtitles("project.json"),
        subtitles("agent/words.srt"),
        call(
            "export_video",
            json!({ "folder": "<scratch>/home/Desktop" }),
        ),
        call(
            "export_video",
            json!({ "folder": "<scratch>/Film.uncut/media" }),
        ),
        call("export_video", json!({ "folder": "<scratch>/data" })),
        call("export_video", json!({ "folder": "<scratch>/home/Hidden" })),
    ];
    let mut talk = Talk::new(&json!([steps]), &[]);
    let work = talk.server.work();
    for folder in ["Away", "home/Desktop", "home/.hidden"] {
        fs::create_dir_all(work.join(folder)).unwrap();
    }
    fs::write(work.join("Away/kept.srt"), "mine").unwrap();
    symlink(work.join("home/.hidden"), work.join("home/Hidden")).unwrap();
    symlink(work.join("Away"), talk.film.join("away")).unwrap();
    symlink(work.join("Away/kept.srt"), talk.film.join("kept.srt")).unwrap();
    talk.turn(&auto("Write the words down"), false);
    for answer in &talk.answers()[2..] {
        assert!(answer.is_refused, "{}: {}", answer.tool, answer.text);
    }
    let away = files_of(&work.join("Away"));
    assert_eq!(away.len(), 1, "{:?}", away.keys());
    assert_eq!(fs::read(work.join("Away/kept.srt")).unwrap(), b"mine");
    assert_eq!(files_of(&work.join("home/Desktop")).len(), 0);
    assert!(read_project(&talk.film)["tracks"].is_array());
}

#[test]
fn a_folder_typed_into_a_question_is_the_users_own_word() {
    let question = json!({ "question": "Where should it go?", "options": ["Desktop"] });
    let steps = [
        read(),
        edit(&[insert_title("one", 0)], "A title"),
        call("ask_user", question),
        call(
            "export_video",
            json!({ "folder": "Desktop", "preset": "draft", "loudness": "off" }),
        ),
    ];
    let export_after = |answer: Value| {
        let mut talk = Talk::new(&json!([steps]), &[]);
        fs::create_dir_all(talk.server.work().join("home/Desktop")).unwrap();
        let turn = talk.client.ok("agent.send", auto("Give it a title"))["turnId"].clone();
        let mut cards = Vec::new();
        loop {
            let state = talk.state(|state| {
                let card = &state["agents"][0]["approval"]["id"];
                let is_over = state["agents"][0]["status"] == "idle";
                is_over && state["turns"][0]["id"] == turn
                    || card.is_string() && !cards.contains(card)
            });
            let card = state["agents"][0]["approval"]["id"].clone();
            if card.is_null() {
                break;
            }
            let reply = json!({ "id": card, "allow": cards.is_empty(), "answer": answer });
            talk.client.ok("agent.approve", reply);
            cards.push(card);
        }
        (cards.len(), talk.answers()[3].is_refused)
    };
    assert_eq!(
        export_after(json!({ "choices": [], "text": "Desktop" })),
        (1, false)
    );
    assert_eq!(export_after(json!({ "choices": ["Desktop"] })), (2, true));
}

/// A take that holds a few words, on the main track of the film.
fn spoken_film(talk: &mut Talk) {
    let file = talk.server.work().join("Footage/take.mp4");
    clip(&file, "blue");
    transcribed(&talk.film, &file, "so um this is the app um and it works");
    let mut media = video("take", &file);
    media["probe"]["frames"] = 300.into();
    let item = json!({ "id": "talk", "type": "clip", "media": "take", "in": 0, "duration": 300 });
    talk.client.ok(
        "project.edit",
        json!({ "ops": [
            { "op": "add_media", "media": media },
            { "op": "insert_item", "track": "main", "item": item },
        ] }),
    );
}

fn changes() -> Vec<Value> {
    vec![
        bring("<scratch>/Footage/more.mp4"),
        call(
            "transcript_edit",
            json!({ "item": "talk", "remove": [{ "from": 1, "to": 1 }] }),
        ),
        call("captions_make", json!({ "media": "take" })),
        call(
            "generate_media",
            json!({ "generator": "generate.svg", "prompt": "A red dot", "name": "dot" }),
        ),
        read(),
        edit(&[insert_title("one", 0)], "A title"),
        call(
            "timeline_edit",
            json!({ "baseRevision": 0, "summary": "Old", "ops": [insert_title("two", 90)] }),
        ),
    ]
}

#[test]
fn a_turns_undo_takes_back_what_every_tool_changed() {
    let mut talk = Talk::new(&json!([changes()]), &[]);
    clip(&talk.server.work().join("Footage/more.mp4"), "green");
    spoken_film(&mut talk);
    let before = read_project(&talk.film);
    let turn = talk.turn(&auto("Do it all in <scratch>/Footage"), true);
    let answers = talk.answers();
    let (last, done) = answers.split_last().unwrap();
    for answer in done {
        answer.expect_ok();
    }
    last.expect_refused("baseRevision 0");
    assert_eq!(turn["edits"].as_array().unwrap().len(), 5, "{turn}");
    let after = read_project(&talk.film);
    assert_ne!(before, after);
    talk.client
        .ok("agent.undoTurn", json!({ "turnId": turn["id"] }));
    assert_eq!(read_project(&talk.film), before);
    talk.client
        .ok("agent.redoTurn", json!({ "turnId": turn["id"] }));
    assert_eq!(read_project(&talk.film), after);
}

#[test]
fn a_chat_that_only_looks_changes_nothing() {
    let mut steps = changes();
    steps.extend([
        call(
            "graphic_write",
            json!({ "name": "a.js", "script": "export default () => [];" }),
        ),
        call(
            "shader_write",
            json!({ "name": "dim", "body": "return vec4f(0.0);" }),
        ),
        call("subtitles_export", json!({})),
        call(
            "export_video",
            json!({ "folder": "<scratch>/home/Desktop" }),
        ),
        call(
            "media_describe",
            json!({ "media": "take", "moments": [{ "start": 0, "end": 9, "text": "Blue" }] }),
        ),
        call("library_add", json!({ "id": "sfx:click" })),
        call(
            "media_download",
            json!({ "url": "https://example.com/a.png" }),
        ),
    ]);
    let mut talk = Talk::new(&json!([steps]), &[]);
    clip(&talk.server.work().join("Footage/more.mp4"), "green");
    fs::create_dir_all(talk.server.work().join("home/Desktop")).unwrap();
    spoken_film(&mut talk);
    let before = files_of(&talk.film);
    let turn = talk.turn(&json!({ "prompt": "Do it all", "access": "look" }), true);
    for answer in talk.answers() {
        if answer.tool != "project_read" {
            answer.expect_refused("Look only");
        }
    }
    assert!(turn.get("edits").is_none_or(|edits| edits == &json!([])));
    assert_eq!(files_of(&talk.film), before);
    assert_eq!(files_of(&talk.server.work().join("home/Desktop")).len(), 0);
}

#[test]
fn a_turn_exports_a_part_three_times_and_never_over_a_file() {
    let export = |from: u32| {
        let asked = json!({ "preset": "draft", "folder": "Desktop", "name": "Part", "from": from, "to": from + 5, "loudness": "off" });
        call("export_video", asked)
    };
    let mut steps = vec![read(), edit(&[insert_title("one", 0)], "A title")];
    steps.extend([export(0), export(0), export(0), export(0), export(10)]);
    let mut talk = Talk::new(&json!([steps]), &[]);
    let desktop = talk.server.work().join("home/Desktop");
    fs::create_dir_all(&desktop).unwrap();
    symlink(desktop.join("gone.mp4"), desktop.join("Part.mp4")).unwrap();
    talk.turn(&auto("Export the parts to Desktop"), false);
    let answers = talk.answers();
    let saved = |place: usize| answers[place].expect_ok().json()["saved"].clone();
    let at = |name: &str| json!(desktop.join(name));
    assert_eq!(
        [saved(2), saved(3), saved(4)],
        ["Part 2.mp4", "Part 3.mp4", "Part 4.mp4"].map(at)
    );
    answers[5].expect_refused("already exported 3 videos of this part");
    assert_eq!(saved(6), at("Part 5.mp4"));
    assert!(!desktop.join("gone.mp4").exists());
}

pub(super) fn film_bytes() -> Vec<u8> {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("veo.mp4");
    clip(&file, "purple");
    fs::read(file).unwrap()
}

pub(super) fn google(film: Vec<u8>) -> impl Fn(&Asked, &str) -> Said {
    move |asked, here| {
        if asked.path.ends_with(":predictLongRunning") {
            return Said::json(200, &json!({ "name": "models/veo/operations/fast" }));
        }
        if asked.path.ends_with("operations/fast") {
            let video = json!({ "video": { "uri": format!("{here}/files/veo.mp4") } });
            let response = json!({ "generateVideoResponse": { "generatedSamples": [video] } });
            return Said::json(200, &json!({ "done": true, "response": response }));
        }
        Said {
            status: 200,
            kind: "video/mp4",
            body: film.clone(),
        }
    }
}

fn with_google(plan: &Value) -> (Talk, Web) {
    let web = Web::new(google(film_bytes()));
    let addresses = web.addresses();
    let mut talk = Talk::with(plan, &[], |mut options| {
        options.service_addresses = addresses;
        options
    });
    let key = json!({ "provider": "google", "key": KEY });
    talk.client.ok("keys.set", key);
    (talk, web)
}

fn lake() -> Value {
    call(
        "generate_media",
        json!({ "generator": "generate.veo", "prompt": "a lake at dawn", "seconds": 4 }),
    )
}

#[test]
fn what_costs_more_than_a_dollar_waits_for_a_yes() {
    let (mut talk, web) = with_google(&json!([[lake()]]));
    talk.turn(&auto("Make a lake"), false);
    let answers = talk.answers();
    answers[0].expect_refused("The user didn't allow it (about $1.60 on their Google key).");
    assert!(web.asked().is_empty(), "{:?}", web.asked());
    assert_eq!(read_project(&talk.film)["media"], json!([]));
}

#[test]
fn a_turn_spends_ten_dollars_at_most() {
    let lakes: Vec<_> = (0..7).map(|_| lake()).collect();
    let (mut talk, web) = with_google(&json!([lakes]));
    let turn = talk.turn(&auto("Make lakes"), true);
    let answers = talk.answers();
    for answer in &answers[..6] {
        answer.expect_ok();
    }
    answers[6].expect_refused("past $10.00 of estimated spend ($9.60 so far)");
    assert_eq!(turn["spend"], 9.6);
    let asked = web.asked().into_iter();
    let orders = asked.filter(|asked| asked.path.ends_with(":predictLongRunning"));
    assert_eq!(orders.count(), 6);
    let results = fs::read_to_string(talk.server.folder.path().join("results.jsonl")).unwrap();
    assert!(!results.contains(KEY));
}

#[test]
fn an_edit_on_a_revision_that_was_never_given_is_refused() {
    let on = |revision: u32| {
        let ops = [insert_title(&format!("title-{revision}"), revision * 90)];
        call(
            "timeline_edit",
            json!({ "baseRevision": revision, "summary": "A title", "ops": ops }),
        )
    };
    let mut talk = Talk::new(&json!([[on(7), read(), on(9), on(1)]]), &[]);
    talk.client.ok(
        "project.edit",
        json!({ "ops": [insert_title("mine", 900)] }),
    );
    talk.turn(&auto("Titles"), true);
    let answers = talk.answers();
    answers[0].expect_refused("baseRevision 7 isn't a revision you were given");
    answers[2].expect_refused("baseRevision 9 isn't a revision you were given");
    answers[3].expect_ok();
}

/// The part of a film that is played, in seconds, as ffmpeg reads the file.
fn seconds_of(file: &Path) -> f64 {
    let mut ffprobe = Command::new("ffprobe");
    ffprobe.args([
        "-v",
        "error",
        "-show_entries",
        "format=duration",
        "-of",
        "csv=p=0",
    ]);
    let told = ffprobe.arg(file).output().unwrap().stdout;
    String::from_utf8(told).unwrap().trim().parse().unwrap()
}

#[test]
fn only_the_marked_part_is_exported() {
    let steps = [call(
        "export_video",
        json!({ "preset": "draft", "folder": "Desktop", "range": "marks", "loudness": "off" }),
    )];
    let mut talk = Talk::new(&json!([steps]), &[]);
    let desktop = talk.server.work().join("home/Desktop");
    fs::create_dir_all(&desktop).unwrap();
    let title = json!({ "op": "update_item", "item": "long", "set": { "duration": 120 } });
    talk.client.ok(
        "project.edit",
        json!({ "ops": [insert_title("long", 0), title] }),
    );
    let message = json!({
        "prompt": "Export the marks to Desktop",
        "access": "auto",
        "ranges": { "marks": { "from": 30, "to": 60 } },
    });
    talk.turn(&message, false);
    let saved = talk.answers()[0].expect_ok().json();
    let seconds = seconds_of(Path::new(saved["saved"].as_str().unwrap()));
    assert!((seconds - 1.0).abs() < 0.05, "{seconds} s");
}

#[test]
fn an_outside_agent_cant_cancel_the_export_of_uncuts_own() {
    let asked = json!({ "preset": "draft", "folder": "Desktop", "loudness": "off" });
    let steps = [call("export_video", asked)];
    let mut talk = Talk::new(&json!([steps]), &[]);
    fs::create_dir_all(talk.server.work().join("home/Desktop")).unwrap();
    let title = json!({ "ops": [insert_title("one", 0)] });
    talk.client.ok("project.edit", title);
    talk.turn(&auto("Export it to Desktop"), false);
    talk.answers()[0].expect_ok();
    let params = json!({ "name": "export_status", "arguments": { "cancel": true } });
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
    let answering = talk.server.service.answer_outside(message);
    let answer = tokio::runtime::Runtime::new().unwrap().block_on(answering);
    let answer = answer.unwrap()["result"].take();
    assert_eq!(answer["isError"], true, "{answer}");
    assert!(answer.to_string().contains("isn't yours"), "{answer}");
}

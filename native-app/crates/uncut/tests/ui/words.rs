//! The transcript: reading it, cutting by it, and what it says when there is none.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::Ordering;

use serde_json::{Value, json};

use crate::app::{App, At};
use crate::real::{Place, clips, import, make};
use crate::studio::{NARROW, pointer, ready, rests, say};
use crate::talk::{MODEL, Talk, WIDE, answer, count, model_server, revision, text, tone_of, word};

/// Limits hold for the release build.
const IS_FAST: bool = cfg!(not(debug_assertions));

fn lengths(app: &mut App) -> Vec<f64> {
    let clips = clips(app, "V1");
    let lengths = clips.iter().map(|clip| clip["duration"].as_f64().unwrap());
    lengths.collect()
}

fn job(app: &mut App) -> Value {
    let state = app.state_now();
    let jobs = state["analyses"]["jobs"].as_array().cloned();
    let mut jobs = jobs.unwrap_or_default().into_iter();
    jobs.rfind(|job| job["analyzer"] == "transcript")
        .unwrap_or_default()
}

#[test]
fn words_are_read_picked_and_cut_as_one_edit() {
    let talk = Talk::new();
    let mut app = talk.open();
    assert_eq!(count(&mut app), 0);
    app.picture("words-none");
    app.press("Transcribe talk.mp4");
    app.until("the words", |app| count(app) == 12);
    assert!(text(&mut app).starts_with("So um welcome to the quiet harbour."));
    app.until("the pauses", |app| {
        !app.state()["words"]["pauses"].is_null()
    });
    app.picture("words");
    let (from, to) = (word(&mut app, 5), word(&mut app, 6));
    let before = revision(&mut app);
    app.drag(from, to, "");
    assert_eq!(
        app.state()["words"]["picked"],
        json!({ "start": 5, "end": 7 })
    );
    assert!(app.says("2 words"));
    app.picture("words-picked");
    app.press("Cut the selected words");
    app.until("the cut", |app| count(app) == 10);
    assert_eq!(revision(&mut app), before + 1.0);
    let after = lengths(&mut app);
    assert_eq!(after.len(), 2, "{after:?}");
    let left: f64 = after.iter().sum();
    assert!((205.0..228.0).contains(&left), "{left} frames are left");
    app.key("cmd+z");
    app.until("all again", |app| count(app) == 12);
    assert_eq!(lengths(&mut app), [240.0]);
}

#[test]
fn an_agent_points_at_the_words_it_reads() {
    let read = json!({ "tool": "transcript_read", "args": { "media": "m-talk" } });
    let look = json!({ "tool": "measure", "args": { "items": ["clip-1"] } });
    let work = json!([[read, { "sleep": 4000 }, look, { "sleep": 60_000 }]]);
    let talk = Talk::new().with_agents(&work);
    let mut app = talk.read();
    ready(&mut app);
    let first = word(&mut app, 0);
    say(&mut app, "What is said here?");
    app.until("its pointer at the first word", |app| {
        let is_near = |at: At| (at.0 - first.0).abs() < 60.0 && (at.1 - first.1).abs() < 40.0;
        pointer(app).is_some_and(is_near)
    });
    app.picture_now("agent-reads");

    let empty = app.on_lane("V2", 60.0);
    app.click(empty);
    let lane = app.on_lane("V1", 0.0).1;
    app.until("its pointer on the clip", |app| {
        pointer(app).is_some_and(|at| at.1 > lane)
    });
    app.wait();
    assert!(app.selected().is_empty());
    let name = pointer(&mut app).unwrap();
    app.click(name);
    assert!(
        !app.selected().is_empty(),
        "the click is for what lies under"
    );
}

#[test]
fn a_press_on_a_word_goes_there_and_playing_marks_the_word_alone() {
    let talk = Talk::new();
    let mut app = talk.read();
    let at = word(&mut app, 7);
    app.click(at);
    let frame = app.number("frame");
    assert!((126.0..=130.0).contains(&frame), "Boats is at {frame}");
    app.key("escape");
    let first = word(&mut app, 0);
    app.click(first);
    let draws = |app: &mut App| {
        let rest = app.tell(json!({ "do": "rest", "seconds": 0.0 }));
        rest["after"]["window"].clone()
    };
    app.key("space");
    app.until("the third word", |app| {
        app.state_now()["words"]["spoken"] == json!(2)
    });
    let before = draws(&mut app);
    app.until("the sixth word", |app| {
        app.state_now()["words"]["spoken"] == json!(5)
    });
    assert_eq!(draws(&mut app), before, "the window stays as it is");
    app.key("space");
}

#[test]
fn it_works_from_the_keyboard() {
    let talk = Talk::new();
    let mut app = talk.read();
    let at = word(&mut app, 0);
    app.click(at);
    app.key("shift+right");
    app.key("shift+right");
    assert_eq!(
        app.state()["words"]["picked"],
        json!({ "start": 0, "end": 3 })
    );
    app.key("delete");
    app.until("the cut", |app| count(app) == 9);
    assert!(text(&mut app).starts_with("to the quiet"));
    app.key("cmd+z");
    app.until("back", |app| count(app) == 12);
}

#[test]
fn fillers_and_pauses_go_at_once() {
    let talk = Talk::new();
    let mut app = talk.read();
    assert_eq!(app.state()["words"]["fillers"][0], 1);
    app.press("Remove fillers");
    app.until("no filler", |app| count(app) == 11);
    assert!(text(&mut app).starts_with("So welcome"));
    let long: f64 = lengths(&mut app).iter().sum();
    app.until("found again", |app| {
        app.state()["words"]["pauses"][0]
            .as_u64()
            .is_some_and(|it| it > 0)
    });
    app.press("Remove pauses");
    app.until("shorter", |app| {
        lengths(app).iter().sum::<f64>() < long - 20.0
    });
    assert_eq!(count(&mut app), 11, "no word goes with a pause");
    app.press("Pauses longer than, 0.5 s");
    app.press("2 s");
    app.until("counted", |app| !app.state()["words"]["pauses"].is_null());
    app.picture("words-swept");
}

const TAKES: [&str; 4] = ["7.2", "7.4", "7.6", "7.8"];

/// The talk again, each time a little longer.
fn takes(talk: &Talk) -> [PathBuf; 4] {
    let clip = talk.clip();
    TAKES.map(|seconds| {
        let path = talk.place.path().join(format!("take {seconds}.mp4"));
        let clip = clip.to_str().unwrap();
        make(&["-i", clip, "-t", seconds, "-c", "copy"], &path);
        path
    })
}

fn headings(app: &mut App) -> Vec<String> {
    let nodes = app.tree().into_iter();
    let names = nodes.map(|node| node["name"].as_str().unwrap_or_default().to_string());
    names
        .filter(|name| name.starts_with("take ") && name.contains(".mp4, 0:"))
        .collect()
}

#[test]
fn several_takes_are_transcribed_in_their_order_before_anything_is_swept() {
    let talk = Talk::new();
    let takes = takes(&talk);
    let mut app = talk.open_at(WIDE);
    import(&mut app, &takes.each_ref().map(PathBuf::as_path));
    for (index, name) in TAKES.iter().enumerate() {
        app.press(&format!("Add take {name}.mp4 to the end of the main track"));
        app.until("on the timeline", |app| clips(app, "V1").len() == index + 1);
    }
    app.press("Transcript");
    app.press("Transcribe take 7.2.mp4");
    app.until("the first words", |app| count(app) == 12);
    let slow = talk.tool("slow");
    fs::write(&slow, "").unwrap();
    app.press("Transcribe all 3");
    app.until("the first one", |app| {
        app.says_now("Transcribing… 43 %") && app.says_now("After transcribing")
    });
    let project = talk.place.saved();
    let mut tracks = project["tracks"].as_array().unwrap().iter();
    let main = tracks.find(|track| track["role"] == "main").unwrap();
    let order = main["items"].as_array().unwrap().iter();
    let order: Vec<_> = order.map(|item| item["media"].clone()).collect();
    let jobs = app.state_now()["analyses"]["jobs"].clone();
    let jobs = jobs.as_array().unwrap().iter();
    let jobs = jobs.filter(|job| job["analyzer"] == "transcript" && job["phase"] != "Done");
    let asked: Vec<_> = jobs.map(|job| job["media"].clone()).collect();
    assert_eq!(asked, order[1..]);
    app.picture_now("words-all-working");
    app.press("Remove fillers");
    fs::remove_file(&slow).unwrap();
    app.until("the words", |app| count(app) == 48);
    assert_eq!(clips(&mut app, "V1").len(), 4);
    app.until("the fillers", |app| app.says("4, "));
    app.press("Remove fillers");
    app.until("no filler", |app| count(app) == 44);
    assert_eq!(clips(&mut app, "V1").len(), 8);
    app.picture("words-of-takes");
    app.resize(960, 640);
    app.press("Library");
    app.picture("words-of-takes-960");
    let headings = headings(&mut app);
    assert!(headings.len() <= 4, "{headings:?}");
}

/// Makes the stored transcript one of an older Uncut, whose words weren't put on their sound.
fn age_the_transcript(talk: &Talk) {
    let folders = fs::read_dir(talk.place.film().join(".cache/analysis")).unwrap();
    let stored = folders.map(|folder| folder.unwrap().path().join("transcript.json"));
    for path in stored.filter(|path| path.exists()) {
        let mut stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let result = stored["result"].as_object_mut().unwrap();
        result.remove("placed");
        for word in result["words"].as_array_mut().unwrap() {
            word.as_object_mut().unwrap().remove("q");
        }
        fs::write(&path, stored.to_string()).unwrap();
    }
}

#[test]
fn an_old_transcript_is_read_again_before_its_fillers_go() {
    let talk = Talk::new();
    talk.read().quit();
    age_the_transcript(&talk);
    let mut app = talk.open_at(WIDE);
    app.press("Transcript");
    app.until("the old words", |app| count(app) == 12);
    app.until("counted", |app| !app.state()["words"]["fillers"].is_null());
    assert!(app.says("Old and inexact"));
    app.picture("words-old");
    app.press("Remove fillers");
    app.wait();
    assert_eq!(count(&mut app), 12, "a cut by inexact times");
    app.press("Read the speech again for exact word times");
    app.until("exact words", |app| {
        !app.says("Read the speech again") && count(app) == 12
    });
    app.press("Remove fillers");
    app.until("no filler", |app| count(app) == 11);
}

#[test]
fn a_locked_main_track_says_why_nothing_can_be_cut() {
    let talk = Talk::new();
    let mut app = talk.read();
    let head = app.place("V1, Main");
    app.pointer("move", head, 0, "");
    app.press("Lock track");
    assert!(app.says("The main track is locked"));
    let (from, to) = (word(&mut app, 2), word(&mut app, 3));
    app.drag(from, to, "");
    app.key("delete");
    app.wait();
    assert_eq!(lengths(&mut app), [240.0]);
    app.picture("words-locked");
}

#[test]
fn a_transcript_that_fails_says_why_and_is_tried_again() {
    let talk = Talk::new();
    fs::write(talk.tool("broken"), "").unwrap();
    let mut app = talk.open();
    app.press("Transcribe talk.mp4");
    app.until("the failure", |app| job(app)["phase"] == "Failed");
    assert!(app.find("Try again talk.mp4").is_some());
    app.picture("words-failed");
    fs::remove_file(talk.tool("broken")).unwrap();
    app.press("Try again talk.mp4");
    app.until("the words", |app| count(app) == 12);
}

#[test]
fn a_transcription_is_stopped_and_started_again() {
    let talk = Talk::new();
    fs::write(talk.tool("slow"), "").unwrap();
    let mut app = talk.open();
    app.press("Transcribe talk.mp4");
    app.until("on its way", |app| job(app)["phase"] == "Running");
    app.picture_now("words-working");
    app.press("Stop transcribing talk.mp4");
    app.until("stopped", |app| job(app)["phase"] == "Cancelled");
    fs::remove_file(talk.tool("slow")).unwrap();
    app.press("Transcribe talk.mp4");
    app.until("the words", |app| count(app) == 12);
}

#[test]
fn a_model_is_downloaded_stopped_resumed_and_used() {
    let (address, asked) = model_server(false);
    let talk = Talk::without_model(&address);
    let mut app = talk.open();
    assert!(app.says("downloads the speech model, 574 MB"));
    app.press("Change the speech model");
    app.picture("words-models");
    let state = |app: &mut App| app.state_now()["analyses"]["downloads"][0].clone();
    let name = {
        let nodes = app.tree();
        let names = nodes.iter().filter_map(|node| node["name"].as_str());
        let mut names = names.filter(|name| name.starts_with("Download "));
        names.next().expect("a model to download").to_string()
    };
    let model = name.trim_start_matches("Download ").to_string();
    app.press(&name);
    let half = talk.place.data().join("models");
    app.until("half of it", |_| {
        let mut files = fs::read_dir(&half).into_iter().flatten().flatten();
        files.any(|file| file.metadata().is_ok_and(|it| it.len() == 10))
    });
    app.picture_now("words-model-downloading");
    app.press(&format!("Stop {model}"));
    app.until("stopped", |app| state(app)["phase"] == "cancelled");
    app.press(&format!("Resume {model}"));
    app.until("the model", |app| {
        app.state_now()["analyses"]["ready"] == true
    });
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    let file = talk.place.data().join(format!("models/ggml-{MODEL}.bin"));
    assert_eq!(fs::read(file).unwrap(), b"twenty bytes of mode");
}

#[test]
fn a_model_that_cannot_come_says_so() {
    let talk = Talk::without_model("http://127.0.0.1:9");
    let mut app = talk.open();
    app.press("Transcribe talk.mp4");
    app.until("the failure", |app| job(app)["phase"] == "Failed");
    assert!(app.find("Try again talk.mp4").is_some());
    app.picture("words-no-model");
}

#[test]
fn a_silent_or_empty_edit_says_what_to_do() {
    let place = Place::new();
    let mut app = place.open();
    app.press("Transcript");
    assert!(app.says("No transcript yet"));
    app.picture("words-empty");
}

#[test]
fn a_transcript_of_twenty_thousand_words_scrolls_and_rests() {
    let talk = Talk::new();
    let word_at = |index: u32| {
        let from = index * 2 / 5;
        (format!("word{index}"), from, from + 1)
    };
    let words: Vec<_> = (0..20_000).map(word_at).collect();
    fs::write(talk.tool("answer.json"), answer(&words).to_string()).unwrap();
    let mut app = talk.open();
    app.press("Transcribe talk.mp4");
    app.until("the words", |app| count(app) > 10_000);
    let at = word(&mut app, 10);
    app.scroll(at, 4000);
    let frames = app.tell(json!({
        "do": "frames", "count": 300, "x": at.0, "y": at.1, "down": 40,
    }));
    println!("twenty thousand words: {frames}");
    if IS_FAST {
        assert!(frames["p95_ms"].as_f64().unwrap() < 4.0, "{frames}");
    }
    app.picture("words-long");
    std::thread::sleep(std::time::Duration::from_secs(2));
    rests(&mut app);
}

#[test]
fn the_transcript_fits_a_small_window() {
    let talk = Talk::new();
    talk.read().quit();
    let mut app = talk.open_at(NARROW);
    app.press("Library");
    app.press("Transcript");
    app.until("the words", |app| count(app) == 12);
    assert!(app.find("Remove fillers").is_none());
    app.picture("words-narrow");
    app.press("Show the transcript tools");
    assert!(app.find("Remove fillers").is_some());
    app.picture("words-narrow-tools");
}

#[test]
fn transcribing_stands_still_during_an_export_and_goes_on_after_it() {
    let talk = Talk::new();
    let mut app = talk.open();
    let slow = talk.tool("slow");
    fs::write(&slow, "").unwrap();
    app.press("Transcribe talk.mp4");
    app.until("the first part", |app| {
        job(app)["progress"].as_f64() > Some(0.3)
    });
    app.key("cmd+e");
    app.key("cmd+return");
    app.until("it waits", |app| {
        job(app)["words"] == "Waiting for the export to finish"
    });
    fs::remove_file(&slow).unwrap();
    app.key("escape");
    app.picture("words-wait-for-export");
    app.until("the export", |app| {
        let read = count(app);
        let is_done = app.state_now()["exports"][0]["phase"] == "done";
        assert!(is_done || read == 0, "it goes on during the export");
        is_done
    });
    app.until("the words", |app| count(app) == 12);
}

/// Words without a pause between them, the "um" among them.
fn on_the_coast() -> Vec<(String, u32, u32)> {
    let said = "So um this is the coast in the early morning. \
                The light comes in low, and the water is quiet.";
    let mut from = 100;
    let words = said.split(' ').map(|word| {
        let to = from + if word == "um" { 130 } else { 420 };
        let heard = (word.to_string(), from, to);
        from = to;
        heard
    });
    words.collect()
}

#[test]
fn a_voice_under_silent_pictures_is_read_and_its_um_goes_when_it_is_picked() {
    let talk = Talk::new();
    let words = on_the_coast();
    fs::write(talk.tool("answer.json"), answer(&words).to_string()).unwrap();
    let make = |name: &str, input: &str| {
        let path = talk.place.path().join(name);
        let mut ffmpeg = Command::new("ffmpeg");
        ffmpeg.args(["-v", "error", "-y", "-threads", "2", "-filter_threads", "2"]);
        ffmpeg.args(["-f", "lavfi", "-i", input]);
        assert!(ffmpeg.arg(&path).status().unwrap().success());
        path
    };
    let coast = make("coast.mp4", "testsrc2=s=640x360:r=30:d=9");
    let voice = make("voice.wav", &tone_of(&words));
    let mut app = talk.open_at(WIDE);
    import(&mut app, &[&coast, &voice]);
    app.press("Add coast.mp4 to the end of the main track");
    app.key("home");
    app.press("Add voice.wav at the playhead");
    app.until("both", |app| clips(app, "A1").len() == 1);
    let silent = app.on_lane("V1", 100.0);
    app.click(silent);
    app.press("Transcript");
    app.press("Transcribe voice.wav");
    app.until("the words", |app| count(app) == 20);
    app.until("what can go", |app| {
        !app.state()["words"]["fillers"].is_null()
    });
    assert_eq!(app.state()["words"]["source"], 0);
    app.picture("words-voice");
    assert!(app.says("1, too close to cut"));
    crate::captions::make(&mut app);
    app.picture("words-voice-captions");
    app.press("Transcript");
    let um = word(&mut app, 1);
    app.click(um);
    app.press("Cut the selected words");
    app.until("the cut", |app| count(app) == 19);
    assert!(text(&mut app).starts_with("So this is"));
    app.until("none left", |app| app.says("None found"));
    app.picture("words-voice-cut");
    app.press("What to read, voice.wav, Audio");
    app.press("Main track");
    app.wait();
    assert!(app.says("No transcript yet"));
}

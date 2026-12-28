//! `uncut mcp` without a window to show a card in: what the user didn't allow is refused at once.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::runtime::Runtime;
#[cfg(target_os = "macos")]
use uncut_mac::capture::{DrawnAccess, DrawnMac, drawn_recorder};
#[cfg(target_os = "macos")]
use uncut_media::capture::Part;
use uncut_protocol::{
    KeyProvider, KeysSet, PluginsEnable, ProjectAt, ProjectOpen, SetKey, WhichPlugin, call as ask,
};
use uncut_server::{Asks, Cards, Service};

use super::agent_tools::{KEY, film_bytes, google};
use crate::support::alone::{Alone, Said, command, film};
use crate::support::projects::clip;
use crate::support::web::Web;
use crate::support::{options, read_project, titles};

const AT_ONCE: Duration = Duration::from_secs(10);

/// One press in Uncut's settings.
fn add_argent(work: &Path) {
    let app = Service::start(options(work)).unwrap();
    let argent = WhichPlugin {
        id: "argent.capture".into(),
    };
    Runtime::new()
        .unwrap()
        .block_on(ask::<PluginsEnable>(&app.client(), argent))
        .unwrap();
}

fn agent_on(work: &Path, film: &Path, allowed: &[&str]) -> Alone {
    let at = film.display().to_string();
    let helpers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/helpers");
    let mut arguments = vec!["--project", &at];
    arguments.extend(allowed);
    let mut command = command(work, &arguments);
    command
        .env("ARGENT_BIN", helpers.join("fake-argent/argent"))
        .env("FAKE_ARGENT_LOG", work.join("argent.log"));
    Alone::of(&mut command)
}

fn colours(hex: &str) -> Value {
    json!([{ "hex": hex, "role": "accent" }])
}

/// A call of every kind that needs no key, with the kind's flag.
fn that_need_a_yes(
    work: &Path,
    film: &Path,
    agent: &mut Alone,
) -> [(&'static str, &'static str, Value); 6] {
    clip(&work.join("take.mp4"), "red");
    let taken = json!({ "path": work.join("take.mp4") });
    agent.call("media_import", taken).ok();
    let take = &read_project(film)["media"][0]["id"];
    let elsewhere = work.join("elsewhere/look.mp4");
    clip(&elsewhere, "green");
    let boot = json!({ "device": "iPad Air" });
    let kit = json!({ "name": "House", "colors": colours("#0055FF") });
    [
        ("screen", "screen_record", json!({ "seconds": 2 })),
        (
            "voice",
            "voice_clone",
            json!({ "media": take, "name": "Me" }),
        ),
        ("device", "argent_boot", boot),
        ("brand", "brand_write", kit),
        ("read", "reference_frames", json!({ "path": elsewhere })),
        (
            "export",
            "export_video",
            json!({ "preset": "draft", "loudness": "off", "folder": work.join("home/Movies") }),
        ),
    ]
}

fn delete(agent: &mut Alone, id: &str) -> Said {
    let base = agent.revision();
    let op = json!({ "op": "delete_item", "item": id });
    agent.edit(&base, &[op], "Take it out")
}

#[test]
fn every_kind_of_card_is_refused_at_once_and_names_its_flag() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Cards");
    add_argent(&work);
    let mut agent = agent_on(&work, &film, &[]);
    assert!(agent.tools().contains(&"argent_boot".to_string()));
    agent.title("one", 0);
    let calls = that_need_a_yes(&work, &film, &mut agent);
    let house = json!({ "name": "House", "colors": colours("#FF0000") });
    agent.call("brand_write", house).ok();
    let before = read_project(&film);

    let since = Instant::now();
    delete(&mut agent, "one").refused(&["--allow edit", "without a window"]);
    for (flag, tool, arguments) in calls {
        let said = agent.call(tool, arguments);
        let is_kept = said.has_failed || said.json()["saved"].is_null();
        assert!(is_kept, "{}", said.text);
        for words in [&*format!("--allow {flag} "), "without a window"] {
            assert!(said.text.contains(words), "{}", said.text);
        }
    }
    let question = agent.call("ask_user", json!({ "question": "Which song?" }));
    assert!(question.text.contains("your own chat"), "{}", question.text);
    assert!(!question.text.contains("--allow"), "{}", question.text);
    assert!(since.elapsed() < AT_ONCE, "{:?}", since.elapsed());
    assert_eq!(read_project(&film), before);
}

#[test]
fn what_the_user_allowed_in_the_command_is_done_without_a_card() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Allowed");
    add_argent(&work);
    let mut agent = agent_on(&work, &film, &["--allow", "edit,brand", "--allow", "read"]);
    agent.title("one", 0);
    delete(&mut agent, "one").ok();
    assert!(titles(&json!({ "project": read_project(&film) })).is_empty());
    for hex in ["#FF0000", "#0055FF"] {
        let house = json!({ "name": "House", "colors": colours(hex) });
        agent.call("brand_write", house).ok();
    }
    for (flag, tool, arguments) in that_need_a_yes(&work, &film, &mut agent) {
        let said = agent.call(tool, arguments);
        match flag {
            "read" | "brand" => drop(said.ok()),
            _ => drop(said.refused(&[&format!("--allow {flag} ")])),
        }
    }
}

fn lake(service: &Service, runtime: &Runtime) -> String {
    let asked = json!({ "generator": "generate.veo", "prompt": "a lake at dawn", "seconds": 4 });
    call_on(service, runtime, "generate_media", asked)
}

fn call_on(service: &Service, runtime: &Runtime, tool: &str, arguments: Value) -> String {
    let params = json!({ "name": tool, "arguments": arguments });
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
    let answer = runtime.block_on(service.answer_outside(message)).unwrap();
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    text.to_string()
}

#[test]
fn money_is_spent_only_with_the_flag_and_only_up_to_the_limit() {
    let runtime = Runtime::new().unwrap();
    let web = Web::new(google(film_bytes()));
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Money");
    let start = |allowed| {
        let mut options = options(&work);
        options.cards = Cards::Nowhere(allowed);
        options.service_addresses = web.addresses();
        let service = Service::start(options).unwrap();
        let at = ProjectAt {
            dir: film.display().to_string(),
        };
        let key = SetKey {
            provider: KeyProvider::Google,
            key: KEY.into(),
        };
        runtime
            .block_on(ask::<ProjectOpen>(&service.client(), at))
            .unwrap();
        runtime
            .block_on(ask::<KeysSet>(&service.client(), key))
            .unwrap();
        service
    };
    let service = start(Vec::new());
    let refused = lake(&service, &runtime);
    assert!(refused.contains("--allow generate"), "{refused}");
    assert!(web.asked().is_empty(), "{:?}", web.asked());
    drop(service);

    let service = start(vec![Asks::Generate]);
    for _ in 0..6 {
        let made = lake(&service, &runtime);
        assert!(
            made.contains("mediaId") || made.contains("\"id\""),
            "{made}"
        );
    }
    let refused = lake(&service, &runtime);
    assert!(refused.contains("past $10.00"), "{refused}");
}

/// Records a drawn screen without a window.
#[cfg(target_os = "macos")]
fn recording_on(work: &Path, film: &Path, mac: DrawnMac) -> Service {
    let mut options = options(work);
    options.cards = Cards::Nowhere(vec![Asks::Screen]);
    options.recorder = Some(drawn_recorder(mac));
    let service = Service::start(options).unwrap();
    let at = ProjectAt {
        dir: film.display().to_string(),
    };
    let opened = ask::<ProjectOpen>(&service.client(), at);
    Runtime::new().unwrap().block_on(opened).unwrap();
    service
}

#[cfg(target_os = "macos")]
#[test]
fn a_recording_that_nobody_waits_for_any_more_is_thrown_away() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Screen");
    let service = recording_on(&work, &film, DrawnMac::default());
    let captures = film.join("media/captures");
    let takes = || {
        let files = std::fs::read_dir(&captures).into_iter().flatten();
        let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
        names.filter(|name| !name.starts_with('.')).count()
    };
    let wait_for = |count: usize| {
        let since = Instant::now();
        while takes() != count {
            assert!(since.elapsed() < AT_ONCE, "never {count}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let params = json!({ "name": "screen_record", "arguments": { "seconds": 60 } });
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
    let answering = service.answer_outside(message.clone());
    wait_for(1);
    drop(answering);
    wait_for(0);
    drop(service);

    let silent = DrawnMac {
        silent: vec![Part::Screen],
        ..DrawnMac::default()
    };
    let service = recording_on(&work, &film, silent);
    let answering = service.answer_outside(message);
    wait_for(1);
    drop(answering);
    drop(service);
    assert_eq!(takes(), 0, "the service ended before its recording");
    let media = read_project(&film)["media"].as_array().unwrap().len();
    assert_eq!(media, 0);
}

#[cfg(target_os = "macos")]
#[test]
fn the_screen_is_recorded_without_a_window_when_the_user_and_macos_allow_it() {
    let runtime = Runtime::new().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Screen");
    let start = |access| {
        let mac = DrawnMac {
            access,
            ..DrawnMac::default()
        };
        recording_on(&work, &film, mac)
    };
    let count = |folder: &str| std::fs::read_dir(film.join(folder)).map_or(0, Iterator::count);
    let refusing = start(DrawnAccess::Refused);
    let asked = json!({ "seconds": 1.5, "withMic": true, "source": "Screen 1" });
    let refused = call_on(&refusing, &runtime, "screen_record", asked.clone());
    assert!(refused.contains("System Settings"), "{refused}");
    assert_eq!(count("media/captures"), 0);
    drop(refusing);

    let service = start(DrawnAccess::Allowed);
    let nowhere = json!({ "seconds": 1, "source": "Nowhere" });
    let nowhere = call_on(&service, &runtime, "screen_record", nowhere);
    assert!(nowhere.contains("Screen 1"), "{nowhere}");
    let made = call_on(&service, &runtime, "screen_record", asked);
    let made: Value = serde_json::from_str(&made).unwrap();
    let seconds = made["seconds"].as_f64().unwrap();
    assert!((seconds - 1.5).abs() < 0.3, "{made}");
    assert_eq!(made["width"], 1920, "{made}");
    assert!(made["microphone"]["path"].is_string(), "{made}");
    let media = read_project(&film)["media"].as_array().unwrap().len();
    assert_eq!(media, 2);
    assert_eq!(count("media/captures/.unfinished"), 0);
}

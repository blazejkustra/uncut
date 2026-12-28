//! `uncut mcp` without a window to show a card in: what the user didn't allow is refused at once.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uncut_protocol::{KeyProvider, KeysSet, ProjectAt, ProjectOpen, SetKey, call as ask};
use uncut_server::{Asks, Cards, Service};

use super::agent_tools::{KEY, film_bytes, google};
use crate::support::alone::{Alone, Said, command, film};
use crate::support::projects::clip;
use crate::support::web::Web;
use crate::support::{options, read_project, titles};

const AT_ONCE: Duration = Duration::from_secs(10);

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
    let mut agent = agent_on(&work, &film, &[]);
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

fn lake(service: &Service, runtime: &tokio::runtime::Runtime) -> String {
    let arguments =
        json!({ "generator": "generate.veo", "prompt": "a lake at dawn", "seconds": 4 });
    let params = json!({ "name": "generate_media", "arguments": arguments });
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
    let answer = runtime.block_on(service.answer_outside(message)).unwrap();
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    text.to_string()
}

#[test]
fn money_is_spent_only_with_the_flag_and_only_up_to_the_limit() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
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

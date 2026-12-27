//! What Uncut tells its makers, heard by a server on this computer.

use std::collections::BTreeMap;
use std::fs;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uncut_server::{Destination, Options, Telemetry, Wishes};

use crate::agent_processes::Running;
use crate::support::insert_title;
use crate::support::talk::Talk;
use crate::support::web::{Said, Web};

const PATIENCE: Duration = Duration::from_secs(20);

type Facts = BTreeMap<String, Value>;

fn makers() -> Web {
    Web::new(|_, _| Said::json(200, &json!({})))
}

/// The events so far with what they say.
fn heard(makers: &Web) -> Vec<(String, Facts)> {
    let mut events = Vec::new();
    for asked in makers.asked() {
        assert_eq!(asked.headers["authorization"], "Bearer made-up");
        let sent: Value = serde_json::from_str(&asked.body).unwrap();
        let records = &sent["resourceLogs"][0]["scopeLogs"][0]["logRecords"];
        for record in records.as_array().unwrap() {
            let facts = record["attributes"].as_array().unwrap().iter();
            let value = |it: &Value| it["value"].as_object().unwrap().values().next().cloned();
            let facts =
                facts.map(|it| (it["key"].as_str().unwrap().to_string(), value(it).unwrap()));
            let name = record["body"]["stringValue"].as_str().unwrap();
            events.push((name.to_string(), facts.collect()));
        }
    }
    events
}

fn film(makers: &Web, settings: &Value) -> (Talk, Telemetry) {
    film_with(makers, settings, &[], |options| options)
}

fn film_with(
    makers: &Web,
    settings: &Value,
    variables: &[(&str, &str)],
    change: impl FnOnce(Options) -> Options,
) -> (Talk, Telemetry) {
    let mut kept = None;
    let plan = json!([[{ "text": "A secret answer" }]]);
    let talk = Talk::with(&plan, variables, |options| {
        fs::create_dir_all(&options.data_folder).unwrap();
        let file = options.data_folder.join("settings.json");
        fs::write(file, settings.to_string()).unwrap();
        let place = Destination {
            address: format!("{}/v1/logs", makers.address),
            token: "made-up".into(),
        };
        let folder = &options.data_folder;
        let telemetry = Telemetry::start_with(folder, false, Some(place), Wishes::default());
        kept = Some(telemetry.clone());
        Options {
            telemetry: Some(telemetry),
            ..change(options)
        }
    });
    (talk, kept.unwrap())
}

fn work(talk: &mut Talk) {
    let title = json!({ "ops": [insert_title("title", 0)] });
    talk.client.ok("project.edit", title);
    let jobs = talk.client.request("export.jobs", json!({}));
    let output = talk.server.work().join("secret name.mp4");
    let asked = json!({ "output": output, "quality": "draft", "loudness": "off" });
    talk.client.ok("export.start", asked);
    let is_over = |jobs: &Value| jobs[0]["finishedAt"].is_string();
    let job = talk.client.event_where(jobs, is_over);
    assert_eq!(job[0]["phase"], "done", "{job}");
    let turn = talk.send("a secret prompt");
    talk.over(&turn);
}

#[test]
fn an_export_and_a_turn_are_told_in_numbers() {
    let makers = makers();
    let (mut talk, telemetry) = film(&makers, &json!({}));
    work(&mut talk);
    telemetry.finish();
    let events = heard(&makers);
    let names: Vec<&str> = events.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["app:start", "export:complete", "agent:turn"]);
    let (export, turn) = (&events[1].1, &events[2].1);
    assert_eq!(export["quality"], "draft");
    assert_eq!(export["codec"], "h264");
    assert_eq!(turn["outcome"], "done");
    let known = [
        "app_version",
        "arch",
        "duration_ms",
        "edits",
        "event.name",
        "os",
        "outcome",
        "runtime",
        "steps",
    ];
    assert!(turn.keys().eq(known), "{turn:?}");
    let all: String = makers.asked().into_iter().map(|asked| asked.body).collect();
    assert!(!all.contains("secret") && !all.contains("Users"), "{all}");
}

fn begin_export(talk: &mut Talk, frames: u32) -> (u64, Value) {
    let mut title = insert_title("title", 0);
    title["item"]["duration"] = frames.into();
    talk.client.ok("project.edit", json!({ "ops": [title] }));
    let jobs = talk.client.request("export.jobs", json!({}));
    let output = talk.server.work().join("secret name.mp4");
    let asked = json!({ "output": output, "quality": "draft", "loudness": "off" });
    let started = talk.client.ok("export.start", asked);
    (jobs, started["jobId"].clone())
}

#[test]
fn what_fails_is_told_as_a_fixed_word() {
    let makers = makers();
    let no_agent = [("UNCUT_CLAUDE", "/usr/bin/false")];
    let (mut talk, telemetry) = film_with(&makers, &json!({}), &no_agent, |options| Options {
        export_worker: "/usr/bin/false".into(),
        ..options
    });
    let (jobs, _) = begin_export(&mut talk, 30);
    let is_over = |jobs: &Value| jobs[0]["finishedAt"].is_string();
    talk.client.event_where(jobs, is_over);
    let turn = talk.send("a secret prompt");
    assert_eq!(talk.over(&turn)["status"], "error");
    telemetry.finish();
    let events = heard(&makers);
    let names: Vec<&str> = events.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["app:start", "export:fail", "agent:turn", "agent:fail"]
    );
    assert_eq!(events[1].1["code"], "encode");
    assert_eq!(events[2].1["outcome"], "error");
    assert!(events[3].1["code"].is_string());
    let all: String = makers.asked().into_iter().map(|asked| asked.body).collect();
    assert!(!all.contains("secret") && !all.contains("/usr"), "{all}");
}

#[test]
fn a_cancelled_export_is_told() {
    let makers = makers();
    let (mut talk, telemetry) = film(&makers, &json!({}));
    let (jobs, id) = begin_export(&mut talk, 20_000);
    let renders = |jobs: &Value| jobs[0]["phase"] == "rendering";
    talk.client.event_where(jobs, renders);
    talk.client.ok("export.cancel", json!({ "jobId": id }));
    let is_over = |jobs: &Value| jobs[0]["finishedAt"].is_string();
    talk.client.event_where(jobs, is_over);
    telemetry.finish();
    assert_eq!(heard(&makers)[1].0, "export:cancel");
}

#[test]
fn off_means_nothing_and_a_crash_needs_its_own_yes() {
    let makers = makers();
    let off = json!({ "telemetry": { "enabled": false } });
    let (mut talk, telemetry) = film(&makers, &off);
    work(&mut talk);
    let crash = json!({ "name": "TypeError", "fingerprint": "0123456789abcdef" });
    talk.client.ok("telemetry.crash", crash.clone());
    let state = talk.client.ok("telemetry.set", json!({ "crashes": true }));
    let expected =
        json!({ "enabled": false, "crashes": true, "source": "settings", "configured": true });
    assert_eq!(state, expected);
    talk.client.ok("telemetry.crash", crash);
    telemetry.finish();
    let events = heard(&makers);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].0, "app:crash");
    assert_eq!(events[0].1["error_name"], "TypeError");
}

#[test]
fn a_crash_is_told_at_the_next_start_to_those_who_agreed() {
    for agreed in [true, false] {
        let makers = makers();
        let folder = tempfile::tempdir().unwrap();
        let data = folder.path().join("data");
        fs::create_dir_all(&data).unwrap();
        let settings = json!({ "telemetry": { "enabled": false, "crashes": agreed } });
        fs::write(data.join("settings.json"), settings.to_string()).unwrap();
        let address = format!("{}/v1/logs", makers.address);
        let variables = [
            ("UNCUT_TELEMETRY_ENDPOINT", address.as_str()),
            ("UNCUT_TELEMETRY_TOKEN", "made-up"),
        ];
        let (mut running, _) = Running::start(folder.path(), &variables);
        running.end("-SEGV");
        assert_eq!(data.join("telemetry-crashes.jsonl").exists(), agreed);
        fs::remove_dir_all(folder.path().join("Film.uncut")).unwrap();
        let (mut running, _) = Running::start(folder.path(), &variables);
        running.end("-TERM");
        let since = Instant::now();
        while agreed && makers.asked().is_empty() && since.elapsed() < PATIENCE {
            std::thread::sleep(Duration::from_millis(50));
        }
        let events = heard(&makers);
        assert_eq!(events.len(), usize::from(agreed), "{events:?}");
        if let Some((name, crash)) = events.first() {
            assert_eq!(name, "app:crash");
            assert_eq!(crash["code"], "SIGSEGV");
            assert_eq!(crash["process"], "server");
        }
    }
}

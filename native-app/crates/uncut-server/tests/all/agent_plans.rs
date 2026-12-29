//! What the agent plans is kept beside the project, and what the user changes in it reaches the agent.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::support::talk::{Talk, call, turn_of};

fn until(what: &str, is_so: impl Fn() -> bool) {
    let started = Instant::now();
    while !is_so() {
        assert!(started.elapsed() < Duration::from_secs(60), "never {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn what_the_user_changes_while_the_agent_plans_is_never_written_over() {
    let brief = |duration: &str| {
        json!({ "film": "A teaser", "audience": "Developers", "duration": duration, "formats": ["16:9"],
            "assets": [], "visual": "Dark", "hardLines": [], "deliverables": [] })
    };
    let shots = |title: &str, count: usize| {
        let shot = json!({ "start": 0, "end": 3, "title": title, "entry": "A", "exit": "B", "purpose": "C",
            "assets": [], "still": 0 });
        json!({ "summary": "Shots", "beats": vec![shot; count] })
    };
    let steps = json!([[
        call("brief_write", brief("15 s")),
        { "await": "<scratch>/changed.json" },
    ]]);
    let mut talk = Talk::new(&steps, &[]);
    let turn = talk.send("Make a teaser");
    until("a brief", || talk.answers().len() == 1);
    talk.client
        .ok("agent.planSave", json!({ "brief": brief("8 s") }));
    talk.play(
        "changed.json",
        &json!([
            call("brief_write", brief("20 s")),
            call("storyboard_propose", shots("The agent's", 4)),
            { "text": "Ready." },
        ]),
    );
    let pictures = talk.film.join(".cache/agent-images");
    let first_still = format!("{turn}-s1-0.jpg");
    until("a still", || pictures.join(&first_still).exists());
    let mut theirs = shots("The user's", 1);
    theirs["beats"][0]["still"].take();
    theirs["status"] = "approved".into();
    talk.client
        .ok("agent.planSave", json!({ "storyboard": theirs }));
    let shown =
        talk.state(|state| turn_of(state, &turn).is_some_and(|turn| turn["status"] != "running"));

    let kept = read(&talk.film.join("storyboard.json"));
    for storyboard in [&kept, &shown["plan"]["storyboard"]] {
        assert_eq!(storyboard["beats"][0]["title"], "The user's");
    }
    let refused = talk.answers()[1]
        .expect_refused("the user changed the brief")
        .text
        .clone();
    assert!(refused.contains("duration: 8 s"), "{refused}");
    assert_eq!(read(&talk.film.join("brief.json"))["duration"], "8 s");
}

#[test]
fn a_storyboard_is_the_agents_plan_and_what_the_user_changes_reaches_the_agent_at_work() {
    let brief = json!({ "film": "A teaser for our launch", "audience": "Developers", "duration": "15 s",
        "formats": ["16:9"], "assets": [], "visual": "Dark", "hardLines": ["No invented numbers"], "deliverables": [] });
    let beat = |title: &str| json!({ "start": 0, "end": 3, "title": title, "entry": "A", "exit": "B", "purpose": "C", "assets": [] });
    let propose = |beats: &[Value]| {
        let storyboard = json!({ "summary": "One shot", "beats": beats });
        call("storyboard_propose", storyboard)
    };
    let drawn = ["One", "Two", "Three", "Four", "Five"].map(|title| {
        let mut beat = beat(title);
        beat["still"] = 0.into();
        beat
    });
    let steps = json!([
        [
            call("brief_write", brief.clone()),
            propose(&drawn),
            propose(&[]),
            { "await": "<scratch>/changed.json" },
        ],
        [call("project_read", json!({})), { "text": "It follows the brief now." }],
    ]);
    let mut talk = Talk::new(&steps, &[]);
    let turn = talk.send("Make a teaser");
    until("three answers", || talk.answers().len() == 3);
    let changed = json!({ "summary": "One shot", "beats": [beat("The harbour")], "status": "approved",
        "note": "Start with the sea" });
    talk.client
        .ok("agent.planSave", json!({ "storyboard": changed }));
    talk.play(
        "changed.json",
        &json!([
            propose(&[beat("Mine again")]),
            propose(&[beat("The harbour"), beat("Home")]),
            { "text": "Now it builds." },
            { "await": talk.server.folder.path().join("last.json") },
        ]),
    );
    talk.state(|state| state.to_string().contains("Now it builds."));
    let mut shorter = brief.clone();
    shorter["duration"] = "8 s".into();
    talk.client
        .ok("agent.planSave", json!({ "brief": shorter }));
    talk.play("last.json", &json!([{ "text": "Ready." }]));
    let turn = talk.over(&turn);
    assert_eq!(turn["status"], "done", "{turn}");

    let answers = talk.answers();
    assert_eq!(answers[0].expect_ok().json()["type"], "launch-promo");
    let proposed = answers[1].expect_ok().json();
    assert_eq!(proposed["shots"], 5);
    assert_eq!(proposed["stills"], "Only the first 4 stills were drawn.");
    answers[2].expect_refused("at least one");
    let told = answers[3].expect_refused("the user changed the storyboard");
    assert!(told.text.contains("Start with the sea"), "{}", told.text);
    assert!(told.text.contains("0–3 s The harbour"), "{}", told.text);
    answers[4].expect_ok();
    let more = talk.prompts()[1]["prompt"].as_str().unwrap().to_string();
    assert!(more.contains("The user changed the brief"), "{more}");
    assert!(more.contains("duration: 8 s"), "{more}");
    let items = turn["items"].as_array().unwrap();
    let first = items.iter().find(|it| it["card"]["type"] == "storyboard");
    let beats = first.unwrap()["card"]["storyboard"]["beats"]
        .as_array()
        .unwrap();
    let stills = beats.iter().filter_map(|beat| beat["still"].as_str());
    let widths = stills.map(|still| {
        let still = talk.film.join(".cache/agent-images").join(still);
        image::image_dimensions(still).unwrap().0
    });
    assert_eq!(widths.collect::<Vec<_>>(), [480; 4], "{first:?}");
    let cards = items.iter();
    let cards: Vec<_> = cards
        .filter_map(|item| item["card"]["type"].as_str())
        .collect();
    assert_eq!(cards, ["brief", "storyboard", "storyboard"]);
}

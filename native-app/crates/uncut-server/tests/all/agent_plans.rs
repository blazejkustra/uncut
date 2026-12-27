//! What the agent plans is kept beside the project, and what the user changes in it reaches the agent.

use serde_json::{Value, json};

use crate::support::talk::{Talk, call, turn_of};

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
    talk.state(|state| {
        state["plan"]["storyboard"]["approvedBy"] == "agent"
            && turn_of(state, &turn).is_some_and(|it| it["items"].as_array().unwrap().len() > 4)
    });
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

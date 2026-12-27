//! A storyboard is changed and approved, and the rounds of the critic are read, in the real window
//! with the fake Claude Code.

use std::fs;

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::real::{clips, import};
use crate::studio::{Studio, asks, edit, is_idle, last, reach, read, ready, say, title, until};

fn beat(start: f64, end: f64, title: &str, entry: &str) -> Value {
    json!({ "start": start, "end": end, "title": title, "entry": entry, "exit": "It rests",
        "purpose": "Say where we are", "assets": ["shot.mp4 (4 s, bars)"] })
}

fn storyboard() -> Value {
    let beats = [
        beat(0.0, 4.0, "The road", "The car comes into view"),
        beat(4.0, 9.0, "The town", "Roofs from above"),
        beat(9.0, 15.0, "The evening", "The sun is almost down"),
    ];
    json!({ "summary": "From the road to the evening, on the beat.", "beats": beats })
}

fn planned(studio: &Studio) -> Value {
    let text = fs::read_to_string(studio.place.film().join("storyboard.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn rewrite(app: &mut App, role: &str, name: &str, place: usize, words: &str) {
    let is_it = |node: &Value| node["role"] == role && node["name"] == name;
    let fields = app.tree().into_iter().filter(is_it).collect::<Vec<_>>();
    let At(x, y) = middle(&fields[place]);
    app.click(At(x, y));
    app.key("cmd+a");
    app.write(words);
}

#[test]
fn a_storyboard_and_a_brief_are_changed_by_hand() {
    let brief = json!({ "tool": "brief_write", "args": {
        "film": "A road trip in 15 seconds", "type": "vlog", "duration": "15 s", "audience": "Friends",
        "formats": ["16:9"], "assets": [], "visual": "Warm and calm", "hardLines": [], "deliverables": [],
    } });
    let propose = json!({ "tool": "storyboard_propose", "args": storyboard() });
    let plan = json!([[brief, propose, { "text": "I build it now." }], [propose, { "text": "I change it." }]]);
    let studio = Studio::new(&plan);
    let clip = studio.place.clip("shot.mp4", 4);
    let mut app = studio.open();
    ready(&mut app);
    import(&mut app, &[&clip]);
    say(&mut app, "Make a film of my road trip");
    until(&mut app, "the storyboard", asks);
    app.picture("plan-asked");
    app.press("Edit the shots");
    rewrite(
        &mut app,
        "AXTextField",
        "Name of the shot",
        1,
        "The harbour",
    );
    rewrite(&mut app, "AXTextField", "Length in seconds", 0, "2.5");
    app.picture("plan-edited");
    reach(&mut app, "Add a shot", 570.0);
    app.press("Add a shot");
    reach(&mut app, "Add a shot", 570.0);
    rewrite(&mut app, "AXTextField", "Name of the shot", 3, "Home");
    app.press("Approve");
    let state = until(&mut app, "the end", is_idle);
    assert_eq!(state["chat"]["planApproved"], true, "{}", last(&state));
    let saved = planned(&studio);
    let titles: Vec<_> = saved["beats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|beat| &beat["title"])
        .collect();
    assert_eq!(titles, ["The road", "The harbour", "The evening", "Home"]);
    assert_eq!(
        (&saved["beats"][0]["end"], &saved["beats"][1]["start"]),
        (&json!(2.5), &json!(2.5))
    );
    let told = &studio.results()[1]["result"]["content"][0]["text"];
    let told: Value = serde_json::from_str(told.as_str().unwrap()).unwrap();
    assert_eq!(
        (&told["approved"], &told["changedByUser"]),
        (&json!(true), &json!(true))
    );
    app.picture("plan-approved");
    app.press("Plan");
    app.press("Edit the brief");
    rewrite(&mut app, "AXTextArea", "For", 0, "My family");
    rewrite(&mut app, "AXTextArea", "Never", 0, "No voice-over");
    app.picture("brief-edited");
    app.press("Save the brief");
    app.until("the saved brief", |app| app.says_now("My family"));
    app.picture("brief-saved");
    assert!(app.says("Sound: Standard: a few effects where they help, none on every cut"));
    let brief = fs::read_to_string(studio.place.film().join("brief.json")).unwrap();
    let brief: Value = serde_json::from_str(&brief).unwrap();
    assert_eq!(
        (
            &brief["audience"],
            &brief["hardLines"],
            &brief["by"],
            &brief["type"]
        ),
        (
            &json!("My family"),
            &json!(["No voice-over"]),
            &json!("user"),
            &json!("vlog")
        )
    );
    app.press("Close the plan");
    say(&mut app, "Show me another plan");
    until(&mut app, "the storyboard", asks);
    rewrite(
        &mut app,
        "AXTextField",
        "What should be different",
        0,
        "Start with the sea",
    );
    app.press("Ask for changes");
    until(&mut app, "the end", is_idle);
    let told = &studio.results()[2]["result"]["content"][0]["text"];
    let told: Value = serde_json::from_str(told.as_str().unwrap()).unwrap();
    assert_eq!(
        (&told["approved"], &told["userSaid"]),
        (&json!(false), &json!("Start with the sea"))
    );
    assert_eq!(planned(&studio)["status"], "declined");
}

fn scores(readability: f64) -> Value {
    let names = ["hook", "readability", "motion", "variety", "sound", "brand"];
    let scores = names.map(|name| {
        let score = if name == "readability" {
            readability
        } else {
            9.0
        };
        let scored = json!({ "score": score, "evidence": "f 0 and f 30" });
        (name.to_string(), scored)
    });
    Value::Object(scores.into_iter().collect())
}

#[test]
fn the_rounds_of_the_critic_say_what_it_found_and_what_was_fixed() {
    let found = json!({ "kind": "illegible", "what": "The title is too small to read on a phone",
        "at": 0.5, "fix": "Set it larger." });
    let critic = json!([
        { "scores": scores(4.0), "blockers": [found], "defects": [], "fixes": [],
          "summary": "The opening can't be read." },
        { "scores": scores(9.0), "blockers": [], "defects": [], "summary": "It reads well now.",
          "fixes": [{ "defect": "d1", "verified": true }] },
    ]);
    let review = |fixes: Value| json!({ "tool": "review_submit", "args": { "fixes": fixes } });
    let steps = json!([[
        read(),
        edit("Added a title", &[title("One", 0)]),
        { "text": "The critic looks at it first." },
        review(json!([])),
        edit("Made the title larger", &[title("Two", 60)]),
        review(json!([{ "defect": "d1", "what": "The title is twice as large" }])),
        { "text": "The film is ready." },
    ]]);
    let studio = Studio::new(&steps);
    let answers = studio.place.path().join("critic.json");
    fs::write(&answers, critic.to_string()).unwrap();
    let studio = studio.with("FAKE_CRITIC", &answers.display().to_string());
    let clip = studio.place.clip("shot.mp4", 4);
    let mut app = studio.open();
    ready(&mut app);
    import(&mut app, &[&clip]);
    app.press("Add shot.mp4 to the end of the main track");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    say(&mut app, "Make a teaser");
    until(&mut app, "the end", |state| {
        is_idle(state) && state["chat"]["turns"][0]["status"] == "Done"
    });
    app.picture("critic");
    assert!(app.says("Fixed: The title is twice as large"));
    app.press("Critic passed on round 2");
    app.picture("critic-rounds");
    assert!(app.says("The title is too small to read on a phone"));
}

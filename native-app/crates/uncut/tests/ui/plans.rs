//! A storyboard is changed and approved, and the rounds of the critic are read, in the real window
//! with the fake Claude Code.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::real::{clips, import};
use crate::studio::{Studio, edit, is_idle, reach, read, ready, say, title, until};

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

fn value_of(app: &mut App, name: &str, place: usize) -> Value {
    let fields = app.tree().into_iter().filter(|node| node["name"] == name);
    fields.collect::<Vec<_>>()[place]["value"].clone()
}

/// The fake reads the file as soon as it is there, so it has to be whole then.
fn play(path: &Path, steps: &Value) {
    let aside = path.with_extension("part");
    fs::write(&aside, steps.to_string()).unwrap();
    fs::rename(aside, path).unwrap();
}

/// What the user wrote reached the agent, with the answer of its next tool.
fn told_of(studio: &Studio, words: &str) -> bool {
    let results = studio.results();
    results
        .last()
        .is_some_and(|it| it.to_string().contains(words))
}

#[test]
fn a_storyboard_and_a_brief_are_changed_by_hand_while_the_agent_works() {
    let brief = json!({ "tool": "brief_write", "args": {
        "film": "A road trip in 15 seconds", "type": "vlog", "duration": "15 s", "audience": "Friends",
        "formats": ["16:9"], "assets": [], "visual": "Warm and calm", "hardLines": [], "deliverables": [],
    } });
    let propose = json!({ "tool": "storyboard_propose", "args": storyboard() });
    let studio = Studio::new(&json!([]));
    let go = studio.place.path().join("go.json");
    let more = studio.place.path().join("more.json");
    let plan = json!([[brief, propose, { "text": "I build it now." }, { "await": go }]]);
    fs::write(studio.place.path().join("plan.json"), plan.to_string()).unwrap();
    let clip = studio.place.clip("shot.mp4", 4);
    let mut app = studio.open();
    ready(&mut app);
    import(&mut app, &[&clip]);
    say(&mut app, "Make a film of my road trip");
    app.until("the storyboard", |app| {
        app.says_now("Storyboard with 3 shots")
    });
    app.picture("plan-in-the-chat");
    app.press("Plan");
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
    reach(&mut app, "Save the shots", 585.0);
    rewrite(&mut app, "AXTextField", "Name of the shot", 3, "Home");
    let wish = "What should be different";
    rewrite(&mut app, "AXTextArea", wish, 0, "Start with the sea");
    app.picture("plan-wish");
    app.press("Save the shots");
    let state = until(&mut app, "the user's plan", |state| {
        state["chat"]["planIsUsers"] == true
    });
    assert_eq!(state["chat"]["status"], "Working");
    let saved = planned(&studio);
    let beats = saved["beats"].as_array().unwrap().iter();
    let titles: Vec<_> = beats.map(|beat| &beat["title"]).collect();
    assert_eq!(titles, ["The road", "The harbour", "The evening", "Home"]);
    assert_eq!(
        (&saved["beats"][0]["end"], &saved["beats"][1]["start"]),
        (&json!(2.5), &json!(2.5))
    );
    assert_eq!(saved["beats"][1]["purpose"], "Say where we are");
    play(&go, &json!([read(), { "await": more }]));
    app.until("the shots at the agent", |_| {
        told_of(&studio, "The harbour")
    });
    assert!(told_of(&studio, "Start with the sea"));
    app.picture("plan-changed");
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
    play(&more, &json!([read()]));
    app.until("the brief at the agent", |_| {
        told_of(&studio, "No voice-over")
    });
    until(&mut app, "the end", is_idle);
}

#[test]
fn a_draft_is_kept_when_the_agent_writes_a_newer_plan() {
    let studio = Studio::new(&json!([]));
    let go = studio.place.path().join("go.json");
    let more = studio.place.path().join("more.json");
    let propose = |plan: Value| json!({ "tool": "storyboard_propose", "args": plan });
    let plan = json!([[propose(storyboard()), { "await": go }]]);
    fs::write(studio.place.path().join("plan.json"), plan.to_string()).unwrap();
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Make a film of my road trip");
    app.until("the storyboard", |app| {
        app.says_now("Storyboard with 3 shots")
    });
    app.press("Plan");
    app.press("Edit the shots");
    let name = "Name of the shot";
    rewrite(&mut app, "AXTextField", name, 1, "The harbour");
    assert!(app.find("Look at it").is_none());

    let mut newer = storyboard();
    newer["beats"][0]["title"] = json!("The airport");
    play(&go, &json!([propose(newer), { "await": more }]));
    app.until("the news", |app| app.find("Look at it").is_some());
    app.picture("plan-newer");
    assert_eq!(value_of(&mut app, name, 1), "The harbour");
    app.press("Look at it");
    app.until("the newer plan", |app| app.says_now("The airport, "));
    assert!(app.find("Edit the shots").is_none());
    app.picture("plan-newer-seen");
    app.resize(960, 640);
    app.picture("plan-newer-seen-960");
    app.press("Back to my draft");
    app.wait();
    app.picture("plan-newer-960");
    assert_eq!(value_of(&mut app, name, 1), "The harbour");
    app.resize(1440, 900);
    reach(&mut app, "Save the shots", 585.0);
    app.press("Save the shots");
    until(&mut app, "the user's plan", |state| {
        state["chat"]["planIsUsers"] == true
    });
    let saved = planned(&studio);
    let beats = saved["beats"].as_array().unwrap().iter();
    let titles: Vec<_> = beats.map(|beat| &beat["title"]).collect();
    assert_eq!(titles, ["The road", "The harbour", "The evening"]);
    assert_eq!(saved["beats"][0]["assets"], json!(["shot.mp4 (4 s, bars)"]));
    app.wait();
    assert!(app.find("Look at it").is_none());
    play(&more, &json!([read()]));
    until(&mut app, "the end", is_idle);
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
    let title = |name: &str, start: u32| {
        let mut op = title(name, start);
        op["item"]["duration"] = json!(15);
        op
    };
    let steps = json!([[
        read(),
        edit("Added a title", &[title("One", 0)]),
        { "text": "The critic looks at it first." },
        review(json!([])),
        edit("Made the title larger", &[title("Two", 15)]),
        review(json!([{ "defect": "d1", "what": "The title is twice as large" }])),
        { "text": "The film is ready." },
    ]]);
    let studio = Studio::new(&steps);
    let answers = studio.place.path().join("critic.json");
    fs::write(&answers, critic.to_string()).unwrap();
    let studio = studio.with("FAKE_CRITIC", &answers.display().to_string());
    let clip = studio.place.clip("shot.mp4", 1);
    let mut app = studio.open();
    ready(&mut app);
    import(&mut app, &[&clip]);
    app.press("Add shot.mp4 to the end of the main track");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    say(&mut app, "Make a teaser");
    for tool in 1..=5 {
        let what = format!("the answer of tool {tool}");
        app.until(&what, |_| studio.results().len() >= tool);
    }
    until(&mut app, "the end", |state| {
        is_idle(state) && state["chat"]["turns"][0]["status"] == "Done"
    });
    app.picture("critic");
    assert!(app.says("Fixed: The title is twice as large"));
    app.press("Critic passed on round 2");
    app.picture("critic-rounds");
    assert!(app.says("The title is too small to read on a phone"));
}

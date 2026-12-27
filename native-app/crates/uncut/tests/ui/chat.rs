//! The chat: what is sent, what comes back, what asks, and the way back from an edit.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::app::{App, middle};

const TALL: [&str; 4] = ["--sample", "film", "--size", "1440x900"];

fn open(scene: &str) -> App {
    App::start(&[&TALL[..], &["--chat", scene]].concat())
}

/// Waits for something the agent does.
fn until(app: &mut App, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    let start = Instant::now();
    loop {
        let state = app.tell(json!({ "do": "state" }));
        if holds(&state) {
            return state;
        }
        let chat = &state["chat"];
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "{what} never came: {chat}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn say(app: &mut App, text: &str) {
    let field = app.find_role("AXTextArea", "Message to the agent");
    app.click(middle(&field));
    app.write(text);
    app.key("return");
}

fn is_idle(state: &Value) -> bool {
    state["chat"]["status"] == "Idle"
}

fn asks(state: &Value) -> bool {
    state["chat"]["requests"][0].is_string()
}

fn last_turn(state: &Value) -> &Value {
    let turns = state["chat"]["turns"].as_array().unwrap();
    turns.last().expect("no turn")
}

fn titles(state: &Value) -> usize {
    state["lanes"][0]["clips"].as_array().unwrap().len()
}

#[test]
fn a_message_is_answered_with_an_edit_that_can_be_taken_back() {
    let mut app = open("fresh");
    app.picture("chat-fresh");
    let before = app.state();
    say(&mut app, "Name the shot without a title");
    let state = until(&mut app, "the first step", |state| {
        last_turn(state)["pieces"].as_u64() > Some(0)
    });
    assert_eq!(state["chat"]["status"], "Working");
    let state = until(&mut app, "the answer", |state| {
        let text = last_turn(state)["text"].as_str().unwrap();
        text.split(' ').count() > 6 && !is_idle(state)
    });
    assert_eq!(state["project"]["revision"], 2);
    app.picture("chat-streaming");
    let state = until(&mut app, "the end", is_idle);
    let turn = last_turn(&state);
    assert_eq!(
        (&turn["edits"], &turn["undo"]),
        (&json!(1), &json!("Available"))
    );
    assert_eq!(titles(&state), titles(&before) + 1);
    app.picture("chat-answered");
    app.press("Undo this turn's edits");
    let state = app.state();
    assert_eq!(last_turn(&state)["undo"], "Undone");
    assert_eq!(state["lanes"], before["lanes"]);
    app.press("Redo this turn's edits");
    assert_eq!(titles(&app.state()), titles(&before) + 1);
}

#[test]
fn a_message_waits_for_the_turn_and_the_agent_can_be_stopped() {
    let mut app = open("fresh");
    say(&mut app, "Name a shot");
    say(&mut app, "And the next one");
    let state = until(&mut app, "the waiting message", |state| {
        state["chat"]["queued"].is_string()
    });
    assert_eq!(state["chat"]["queued"], "And the next one");
    let state = until(&mut app, "the second turn", |state| {
        state["chat"]["turns"].as_array().unwrap().len() == 2
    });
    assert_eq!(last_turn(&state)["prompt"], "And the next one");
    assert_eq!(state["chat"]["queued"], Value::Null);
    app.press("Stop the agent");
    let state = app.state();
    assert_eq!(last_turn(&state)["status"], "Stopped");
    assert!(is_idle(&state));
}

#[test]
fn a_permission_is_refused_with_its_button() {
    let mut app = open("permission");
    say(&mut app, "Put soft music under it");
    until(&mut app, "the request", asks);
    app.press("Deny");
    let state = until(&mut app, "the end", is_idle);
    assert_eq!(state["project"]["revision"], 1);
}

#[test]
fn a_permission_is_given_by_key() {
    let mut app = open("permission");
    say(&mut app, "Put soft music under it");
    let state = until(&mut app, "the request", asks);
    assert_eq!(state["chat"]["status"], "Waiting");
    assert!(app.find("An agent is waiting for you").is_some());
    assert!(app.says("left to answer"));
    app.picture("chat-permission");
    app.key("cmd+return");
    let state = until(&mut app, "the end", is_idle);
    assert_eq!(state["chat"]["requests"], json!([]));
}

#[test]
fn a_question_is_answered_by_number_or_in_words() {
    let mut app = open("question");
    say(&mut app, "Make a better opening");
    until(&mut app, "the question", asks);
    app.key("escape");
    app.key("2");
    let chosen = app.find_role("AXRadioButton", "The lighthouse");
    assert_eq!(chosen["value"], "1", "{chosen}");
    app.picture("chat-question");
    app.key("cmd+return");
    until(&mut app, "the end", is_idle);
    assert!(
        app.find("Which shot should open the film? The lighthouse")
            .is_some()
    );
}

#[test]
fn a_storyboard_opens_to_be_read_and_approved() {
    let mut app = open("storyboard");
    assert_eq!(app.state()["chat"]["plan"], true);
    app.picture("chat-storyboard");
    app.press("Approve");
    let state = until(&mut app, "the end", is_idle);
    assert_eq!(state["chat"]["planApproved"], true);
    assert_eq!(state["chat"]["plan"], false);
    app.press("Plan");
    assert_eq!(app.state()["chat"]["plan"], true);
    app.key("escape");
    app.key("escape");
    assert_eq!(app.state()["chat"]["plan"], false);
}

#[test]
fn a_turn_shows_its_steps_and_edits_and_the_project_before_it() {
    let mut app = open("talk");
    app.picture("chat-talk");
    app.press("Worked for 24 s");
    app.press("Looked at 6 shots");
    app.picture("chat-log");
    app.press("Worked for 24 s");
    app.press("Show edits");
    let edit = app.place("Trimmed Shoreline from above to 3.5 s");
    app.pointer("move", edit, 0, "");
    assert_eq!(app.state()["chat"]["marked"], "shot-3");
    app.picture("chat-edits");
    app.click(edit);
    assert_eq!(app.state()["frame"], 210.0);
    let length = app.state()["shownEnd"].as_f64().unwrap();
    let compare = app.place("Compare with before this turn");
    app.pointer("move", compare, 0, "");
    app.pointer("down", compare, 1, "");
    let state = until(&mut app, "the project before", |state| {
        state["shownEnd"].as_f64() > Some(length)
    });
    assert_eq!(state["chat"]["compared"], "turn-1");
    app.picture("chat-compare");
    app.pointer("up", compare, 1, "");
    let state = app.state();
    assert_eq!(state["shownEnd"], length);
    assert_eq!(state["project"]["revision"], 1);
}

#[test]
fn an_edit_of_yours_keeps_a_turn_from_being_undone_alone() {
    let mut app = open("talk");
    app.key("escape");
    let title = app.on_lane("V2", 50.0);
    app.click(title);
    app.key("delete");
    let state = until(&mut app, "the block", |state| {
        last_turn(state)["undo"]
            .as_str()
            .is_some_and(|undo| undo.starts_with("Blocked"))
    });
    assert_eq!(state["project"]["revision"], 2);
    app.press("Undo this turn's edits");
    app.picture("chat-blocked");
    app.press("Undo everything since");
    let state = until(&mut app, "the undo", |state| {
        last_turn(state)["undo"] == "Undone"
    });
    assert_eq!(state["project"]["canUndo"], false);
}

#[test]
fn a_finding_of_the_critic_can_be_intended() {
    let mut app = open("critic");
    app.press("2 things to fix");
    app.picture("chat-critic");
    app.press("Intended, the critic leaves it");
    assert!(app.find("1 thing to fix").is_some());
}

#[test]
fn a_message_points_at_things() {
    let mut app = open("fresh");
    let field = app.find_role("AXTextArea", "Message to the agent");
    app.click(middle(&field));
    app.write("Brighten @lightho");
    assert!(app.find("Suggestions").is_some());
    app.picture("chat-suggestions");
    app.key("down");
    app.key("up");
    app.key("return");
    assert_eq!(app.state()["chat"]["chips"], json!(["The lighthouse"]));
    app.write("and hold @0:12");
    app.key("return");
    let chips = json!(["The lighthouse", "0:12"]);
    assert_eq!(app.state()["chat"]["chips"], chips);
    app.key("escape");
    let clip = app.on_lane("V1", 550.0);
    app.click(clip);
    app.key("cmd+l");
    let chips = app.state()["chat"]["chips"].clone();
    assert_eq!(chips, json!(["The lighthouse", "0:12", "Blue hour"]));
    app.picture("chat-chips");
    app.key("return");
    let state = app.state();
    assert_eq!(last_turn(&state)["prompt"], "Brighten and hold");
    assert_eq!(last_turn(&state)["chips"], chips);
    assert_eq!(state["chat"]["chips"], json!([]));
    until(&mut app, "the end", is_idle);
    app.key("up");
    let field = app.find_role("AXTextArea", "Message to the agent");
    assert_eq!(field["value"], "Brighten and hold");
}

#[test]
fn the_chat_follows_new_words_until_you_scroll() {
    let mut app = open("long");
    assert_eq!(app.state()["chat"]["follows"], true);
    app.picture("chat-long");
    let thread = app.place("Messages");
    app.scroll(thread, 400);
    assert_eq!(app.state()["chat"]["follows"], false);
    app.picture("chat-scrolled");
    app.press("Latest");
    assert_eq!(app.state()["chat"]["follows"], true);
    assert!(app.find("Latest").is_none());
}

#[test]
fn there_can_be_several_agents_and_chats() {
    let mut app = open("talk");
    app.press("New chat");
    let state = app.state();
    assert_eq!(state["chat"]["turns"], json!([]));
    assert_eq!(state["chat"]["chats"], 3);
    app.press("More");
    app.picture("chat-more");
    app.press("Sort the footage by place");
    let state = app.state();
    assert_eq!(last_turn(&state)["prompt"], "Sort the footage by place");
    app.press("Agent, Editor");
    app.press("New agent");
    app.picture("chat-new-agent");
    app.press("General");
    app.wait();
    app.key("return");
    let state = app.state();
    assert_eq!(state["chat"]["agents"], 2);
    assert_eq!(state["chat"]["agent"], "Editor 2");
    assert_eq!(state["chat"]["turns"], json!([]));
    app.press("Agent, Editor 2");
    app.picture("chat-agents");
    app.press("Editor");
    assert_eq!(app.state()["chat"]["agent"], "Editor");
}

#[test]
fn the_composer_chooses_model_effort_and_access() {
    let mut app = open("limit");
    app.picture("chat-limit");
    app.press("Model, Opus 5.6, High effort");
    app.picture("chat-models");
    app.press("Sonnet 5.6");
    app.press("Model, Sonnet 5.6, High effort");
    app.press("Low effort");
    app.press("What the agent may do, Auto");
    app.picture("chat-access");
    app.press("Look only");
    let chat = app.state()["chat"].clone();
    assert_eq!(chat["nextModel"], "Sonnet 5.6");
    assert_eq!(chat["effort"], "Low");
    assert_eq!(chat["access"], "Look only");
    app.press("Edit the waiting message");
    let field = app.find_role("AXTextArea", "Message to the agent");
    assert_eq!(field["value"], "Then add captions in the same font");
    assert_eq!(app.state()["chat"]["queued"], Value::Null);
}

#[test]
fn a_chat_at_rest_draws_nothing() {
    let mut app = open("talk");
    app.press("Worked for 24 s");
    app.key("escape");
    app.rests(3.0);
}

#[test]
fn a_caret_nobody_types_at_stops_blinking() {
    const BLINKS_FOR: Duration = Duration::from_secs(9);
    let mut app = open("fresh");
    let field = app.find_role("AXTextArea", "Message to the agent");
    app.click(middle(&field));
    std::thread::sleep(BLINKS_FOR);
    app.rests(3.0);
}

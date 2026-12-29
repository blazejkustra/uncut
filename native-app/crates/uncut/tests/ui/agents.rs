//! The chat on the real service, with fake programs in the place of Claude Code and Codex.

use std::fs;

use serde_json::{Value, json};
use uncut_store::history::{AgentChange, AgentField, DEFAULT_AGENT_ID, TurnRecord};

use crate::app::{App, At};
use crate::studio::{
    NARROW, Studio, answered, are_over, asks, choose, draft, edit, field, into_sight, is_idle,
    last, named, read, ready, rests, say, timeline_top, title, turns, until,
};

const LONG: &str = "I looked at the whole film first. The opening holds for a long time, so a \
                    title gives the eye something to read while the light comes up.\n\n\
                    - The title stays for two seconds\n- It sits in the lower third";

fn text(words: &str) -> Value {
    json!({ "text": words })
}

fn slowly(words: &str) -> Value {
    json!({ "text": words, "slow": 400 })
}

fn wait_long() -> Value {
    json!({ "sleep": 60_000 })
}

#[test]
fn claude_edits_the_film_and_the_turn_goes_back() {
    let first = [
        json!({ "think": "The opening needs a title." }),
        read(),
        slowly(LONG),
        edit("Add a title", &[title("Harbour", 0)]),
        text("The film opens with its name now."),
    ];
    let studio = Studio::new(&json!([first]));
    let mut app = studio.open();
    ready(&mut app);
    app.picture("agent-ready");
    let before = studio.film();
    say(&mut app, "Give it a title");
    let state = until(&mut app, "the first words", |state| {
        let text = turns(state).last().map(|it| it["text"].to_string());
        text.is_some_and(|text| text.contains("whole film"))
    });
    assert_eq!(state["chat"]["status"], "Working");
    app.picture_now("agent-streaming");
    let state = until(&mut app, "the end", are_over(1));
    let turn = last(&state);
    assert_eq!(
        (&turn["status"], &turn["edits"]),
        (&json!("Done"), &json!(1))
    );
    assert!(studio.film().contains("Harbour"));
    let sent = &studio.prompts()[0]["prompt"];
    assert!(sent.as_str().unwrap().contains("Give it a title"), "{sent}");
    let messages = app.place("Messages");
    app.scroll(messages, 4000);
    let worked = named(&mut app, "Worked for");
    app.click(worked);
    app.press("Thought about it");
    app.picture("agent-worked");
    app.press("Latest");
    app.press("Show edits");
    app.picture("agent-answered");
    app.press("Undo this turn's edits");
    until(&mut app, "the undo", |state| {
        last(state)["undo"] == "Undone"
    });
    assert_eq!(studio.film(), before);
    app.press("Redo this turn's edits");
    until(&mut app, "the redo", |state| {
        last(state)["undo"] == "Available"
    });
    assert!(studio.film().contains("Harbour"));
    rests(&mut app);
}

#[test]
fn an_edit_by_hand_blocks_the_undo_and_says_the_way_back() {
    let first = [
        read(),
        edit("Add a title", &[title("Harbour", 0)]),
        text("Done."),
    ];
    let studio = Studio::new(&json!([first]));
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Give it a title");
    until(&mut app, "the end", are_over(1));
    let (from, to) = (app.on_lane("V2", 20.0), app.on_lane("V2", 40.0));
    app.drag(from, to, "");
    until(&mut app, "the move", |state| {
        state["project"]["revision"] == 2
    });
    app.press("Undo this turn's edits");
    let state = until(&mut app, "the block", |state| {
        last(state)["undo"].to_string().contains("Blocked")
    });
    assert_eq!(state["chat"]["refused"], Value::Null);
    assert!(app.says("A later edit builds on this turn"));
    app.picture("agent-undo-blocked");
    app.press("Undo everything since");
    app.until("the project from before", |_| {
        !studio.film().contains("Harbour")
    });
    app.press("Undo");
    app.until("the way back", |_| studio.film().contains("Harbour"));
}

#[test]
fn messages_wait_go_out_and_the_agent_stops() {
    let plan = [
        json!([text("Looking at the film."), wait_long()]),
        json!([text("The second one is done.")]),
        json!([text("Third."), wait_long()]),
    ];
    let studio = Studio::new(&json!(plan));
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "First");
    until(&mut app, "the first words", |state| {
        turns(state)
            .last()
            .is_some_and(|it| it["text"] == "Looking at the film.")
    });
    say(&mut app, "Second");
    until(&mut app, "the waiting message", |state| {
        state["chat"]["queued"] == "Second"
    });
    say(&mut app, "And more of it");
    until(&mut app, "both in one", |state| {
        state["chat"]["queued"] == "Second\n\nAnd more of it"
    });
    app.picture("agent-waiting-message");
    app.press("Edit the waiting message");
    assert_eq!(draft(&mut app), "Second\n\nAnd more of it");
    until(&mut app, "nothing waiting", |state| {
        state["chat"]["queued"].is_null()
    });
    let at = field(&mut app);
    app.click(at);
    app.key("return");
    until(&mut app, "it waits again", |state| {
        state["chat"]["queued"].is_string()
    });
    app.press("Send now");
    let state = until(&mut app, "the second answer", are_over(2));
    assert_eq!(turns(&state)[0]["status"], "Stopped");
    assert_eq!(last(&state)["prompt"], "Second\n\nAnd more of it");
    assert!(
        answered(&state, "The second one is done."),
        "{}",
        last(&state)
    );
    say(&mut app, "Third");
    until(&mut app, "the third", |state| {
        last(state)["text"] == "Third."
    });
    app.press("Stop the agent");
    let state = until(&mut app, "the stop", are_over(3));
    assert_eq!(last(&state)["status"], "Stopped");
    app.picture("agent-stopped");
    let at = field(&mut app);
    app.click(at);
    app.key("up");
    assert_eq!(draft(&mut app), "Third");
    app.key("up");
    assert_eq!(draft(&mut app), "Second\n\nAnd more of it");
    app.key("down");
    app.key("down");
    assert_eq!(draft(&mut app), "");
    app.write("One line");
    app.key("shift+return");
    app.write("and another");
    assert_eq!(draft(&mut app), "One line\nand another");
    assert_eq!(studio.prompts().len(), 3);
}

#[test]
fn a_question_is_answered_by_choice_in_words_and_by_skipping() {
    let ask = |multi: bool| {
        json!({ "tool": "ask_user", "args": {
            "question": "Which feeling should the opening have?",
            "options": [
                { "label": "Calm", "detail": "Long shots and soft music" },
                { "label": "Quick", "detail": "Cuts on every beat" },
            ],
            "multi": multi, "freeText": true,
        } })
    };
    let plan = [
        json!([ask(false), text("Calm it is.")]),
        json!([ask(true), text("Both.")]),
        json!([ask(false), text("My choice then.")]),
        json!([ask(false), text("As you say.")]),
    ];
    let studio = Studio::new(&json!(plan));
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Make an opening");
    until(&mut app, "the question", asks);
    app.press("Calm");
    app.picture("agent-question");
    app.press("Send");
    until(&mut app, "the answer", are_over(1));
    assert!(app.says("Which feeling should the opening have? Calm"));
    say(&mut app, "Again");
    until(&mut app, "the second question", asks);
    app.press("Calm");
    let skip = app.place("Skip");
    let over = At(skip.0, skip.1 - 60.0);
    into_sight(&mut app, "Quick", over, skip.1 - 36.0);
    app.press("Quick");
    app.press("Send");
    until(&mut app, "both", are_over(2));
    say(&mut app, "Again");
    until(&mut app, "the third question", asks);
    app.press("Skip");
    until(&mut app, "the skip", are_over(3));
    say(&mut app, "Again");
    until(&mut app, "the fourth question", asks);
    let skip = app.place("Skip");
    let over = At(skip.0, skip.1 - 60.0);
    into_sight(&mut app, "Something else", over, skip.1 - 24.0);
    app.press("Something else");
    app.write("Like a postcard");
    app.press("Send");
    until(&mut app, "the words", are_over(4));
    assert!(app.says("Like a postcard"));
    let results = studio.results();
    let said: Vec<String> = results.iter().map(Value::to_string).collect();
    assert!(
        said[0].contains("Calm") && !said[0].contains("Quick"),
        "{}",
        said[0]
    );
    assert!(
        said[1].contains("Calm") && said[1].contains("Quick"),
        "{}",
        said[1]
    );
    assert!(!said[2].contains("Calm"), "{}", said[2]);
    assert!(said[3].contains("Like a postcard"), "{}", said[3]);
}

pub fn command(line: &str) -> Value {
    json!({ "builtin": "Bash", "args": { "command": line }, "result": "ok" })
}

pub fn decisions(studio: &Studio) -> Vec<Value> {
    let results = studio.results().into_iter();
    let decided = results.filter(|it| it["builtin"] == "Bash");
    decided.map(|it| it["decision"].clone()).collect()
}

const LINE: &str = "npm install left-pad";

#[test]
fn a_command_runs_only_after_a_yes() {
    let plan = [
        json!([command(LINE), text("Not needed.")]),
        json!([command(LINE), text("Installed.")]),
        json!([command(LINE), wait_long()]),
    ];
    let studio = Studio::new(&json!(plan));
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Install it");
    let state = until(&mut app, "the request", asks);
    assert_eq!(state["chat"]["status"], "Waiting");
    assert!(app.says("An agent is waiting for you"));
    assert!(app.says(LINE));
    app.picture("agent-permission");
    app.write("wait, why");
    app.key("return");
    until(&mut app, "the written words", |state| {
        state["chat"]["queued"] == "wait, why"
    });
    assert!(
        asks(&app.state()),
        "Enter while writing answered the request"
    );
    assert!(decisions(&studio).is_empty());
    app.press("Remove the waiting message");
    let at = field(&mut app);
    app.click(at);
    app.key("return");
    assert!(asks(&app.state()), "Enter alone answered the request");
    app.press("Deny");
    until(&mut app, "the end", are_over(1));
    assert_eq!(decisions(&studio).len(), 1);
    assert_ne!(
        decisions(&studio)[0]["behavior"],
        "allow",
        "{:?}",
        decisions(&studio)
    );
    say(&mut app, "Do install it");
    until(&mut app, "the second request", asks);
    app.key("cmd+return");
    until(&mut app, "the second end", are_over(2));
    let second = decisions(&studio)[1].to_string();
    assert!(second.contains("allow"), "{second}");
    say(&mut app, "Once more");
    until(&mut app, "the third request", asks);
    app.press("Stop the agent");
    let state = until(&mut app, "the stop", are_over(3));
    assert_eq!(state["chat"]["requests"], json!([]));
    let allowed = decisions(&studio).into_iter();
    let allowed = allowed.filter(|it| it["behavior"] == "allow");
    assert_eq!(allowed.count(), 1, "a stop allowed something");
}

#[test]
fn a_big_edit_waits_for_a_yes_in_ask_first() {
    let removal = json!([
        read(),
        edit(
            "Take the title out",
            &[json!({ "op": "delete_item", "item": "harbour" })]
        ),
    ]);
    let first = json!([read(), edit("Add a title", &[title("Harbour", 0)])]);
    let studio = Studio::new(&json!([first, removal, removal]));
    let mut app = studio.open();
    ready(&mut app);
    choose(&mut app, "What the agent may do", "Ask first");
    say(&mut app, "Give it a title");
    until(&mut app, "a small edit without a card", are_over(1));
    say(&mut app, "Take it out");
    until(&mut app, "the request", asks);
    assert!(app.says("Take the title out"));
    assert!(app.says("Delete ") && !app.says("Deleted "));
    app.picture("agent-big-edit");
    app.press("Don't");
    until(&mut app, "the no", are_over(2));
    assert!(studio.film().contains("Harbour"));
    say(&mut app, "Take it out after all");
    until(&mut app, "the second request", asks);
    app.press("Allow");
    until(&mut app, "the yes", are_over(3));
    assert!(!studio.film().contains("Harbour"));
}

#[test]
fn a_card_that_nobody_answers_ends_as_a_no() {
    let removal = edit(
        "Take the title out",
        &[json!({ "op": "delete_item", "item": "harbour" })],
    );
    let plan = json!([[
        read(),
        edit("Add a title", &[title("Harbour", 0)]),
        removal,
        command(LINE)
    ]]);
    let studio = Studio::new(&plan).with("UNCUT_APPROVAL_MS", "1500");
    let mut app = studio.open();
    ready(&mut app);
    choose(&mut app, "What the agent may do", "Ask first");
    say(&mut app, "Change the title");
    until(&mut app, "the edit's card", asks);
    until(&mut app, "the command's card", |state| {
        state["chat"]["requests"][0]
            .as_str()
            .is_some_and(|it| !it.contains("Take the title out"))
    });
    let state = until(&mut app, "the end", are_over(1));
    assert_eq!(state["chat"]["requests"], json!([]));
    assert!(studio.film().contains("Harbour"));
    assert_ne!(decisions(&studio)[0]["behavior"], "allow");
    let told = studio.results()[2].to_string();
    assert!(told.contains("didn't answer"), "{told}");
    app.picture("agent-no-answer");
}

#[test]
fn an_agent_that_may_only_look_changes_nothing() {
    let turn = json!([
        read(),
        edit("Add a title", &[title("Harbour", 0)]),
        text("I may only look.")
    ]);
    let studio = Studio::new(&json!([turn, turn]));
    let mut app = studio.open();
    ready(&mut app);
    choose(&mut app, "What the agent may do", "Look only");
    app.picture("agent-look-only");
    let before = studio.film();
    say(&mut app, "Give it a title");
    let state = until(&mut app, "the end", are_over(1));
    assert_eq!(state["chat"]["access"], "Look only");
    assert_eq!(last(&state)["edits"], 0);
    assert_eq!(studio.film(), before);
    assert!(app.quit());
    let mut app = studio.open();
    ready(&mut app);
    assert_eq!(app.state()["chat"]["access"], "Look only", "forgotten");
    choose(&mut app, "What the agent may do", "Auto");
    say(&mut app, "Give it a title");
    until(&mut app, "the end", are_over(2));
    assert!(studio.film().contains("Harbour"));
}

#[test]
fn a_full_chat_is_compacted() {
    let fill = |tokens: u32| json!({ "usage": { "input_tokens": tokens }, "model": "fake", "contextWindow": 200_000 });
    let plan = json!([
        [fill(120_000), text("Halfway.")],
        [fill(190_000), text("Nearly full.")],
    ]);
    let studio = Studio::new(&plan)
        .with("FAKE_CONTEXT_WINDOW", "200000")
        .with("FAKE_COMPACT_AT", "195000");
    let mut app = studio.open();
    ready(&mut app);
    assert!(!app.says("Context "));
    say(&mut app, "One");
    until(&mut app, "one", are_over(1));
    app.until("the ring", |app| app.says("Context "));
    say(&mut app, "Two");
    until(&mut app, "two", are_over(2));
    app.until("nearly full", |app| app.says("Context 9"));
    let at = field(&mut app);
    app.click(at);
    app.write("And shorter");
    let tree = app.tree();
    let ring = tree.iter().find(|it| {
        it["name"]
            .as_str()
            .is_some_and(|name| name.starts_with("Context "))
    });
    let about = ring.unwrap()["help"].as_str().unwrap();
    assert!(about.contains("Your draft adds about"), "{about}");
    assert!(about.contains("shortens the chat at 195k"), "{about}");
    let ring = named(&mut app, "Context ");
    app.click(ring);
    app.picture("agent-context");
    app.press("Compact this chat");
    until(&mut app, "the short chat", are_over(3));
    app.until("said", |app| app.says("Compacted the chat"));
    app.until("room again", |app| !app.says("Context 9"));
    app.picture("agent-compacted");
}

#[test]
fn chats_and_agents_live_beside_each_other() {
    let plan = json!([
        [text("Sorted.")],
        [text("A new start.")],
        [text("Working on the sound."), wait_long()],
        [text("Working on the picture."), wait_long()],
    ]);
    let studio = Studio::new(&plan);
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Sort the footage");
    until(&mut app, "one", are_over(1));
    app.press("New chat");
    until(&mut app, "an empty chat", |state| turns(state).is_empty());
    say(&mut app, "Something else");
    until(&mut app, "two", are_over(1));
    app.press("More");
    app.press("Sort the footage");
    let state = until(&mut app, "the older chat", |state| {
        last(state)["prompt"] == "Sort the footage"
    });
    assert_eq!(state["chat"]["chats"], 2);
    app.picture("agent-older-chat");
    app.press("Newest chat");
    until(&mut app, "the newest chat", |state| {
        last(state)["prompt"] == "Something else"
    });
    say(&mut app, "Make the sound better");
    until(&mut app, "the sound", |state| {
        last(state)["text"] == "Working on the sound."
    });
    let first = app.state_now()["chat"]["agent"].clone();
    let switch = named(&mut app, "Agent, ");
    app.click(switch);
    app.press("New agent");
    app.press("Graphics");
    app.wait();
    app.picture_now("agent-name");
    app.write("Titles by Mia");
    app.key("return");
    until(&mut app, "the other agent", |state| {
        state["chat"]["agents"] == 2 && state["chat"]["agent"] != first
    });
    assert_eq!(app.state_now()["chat"]["agent"], "Titles by Mia");
    say(&mut app, "Make the picture better");
    until(&mut app, "the picture", |state| {
        turns(state)
            .last()
            .is_some_and(|turn| turn["text"] == "Working on the picture.")
    });
    let told = studio.prompts().last().unwrap()["prompt"].to_string();
    assert!(
        told.contains("Your focus: text, titles, graphics"),
        "{told}"
    );
    let switch = named(&mut app, "Agent, ");
    app.click(switch);
    app.picture_now("agent-two-agents");
    app.key("escape");
    app.press("More");
    app.press("Stop all agents");
    until(&mut app, "this one stopped", is_idle);
    app.press("More");
    let all = app.find("Stop all agents").unwrap();
    assert_eq!(all["help"], "Unavailable. No agent is working", "{all}");
}

#[test]
fn codex_edits_asks_and_says_its_limits() {
    let plan = json!([
        [read(), edit("Add a title", &[title("Harbour", 0)]), text("Added by Codex.")],
        [{ "command": LINE, "approval": true }, text("Not without you.")],
        [{ "fail": { "message": "Usage limit", "codexErrorInfo": "usageLimitExceeded" } }],
    ]);
    let studio = Studio::new(&plan);
    let mut app = studio.open();
    ready(&mut app);
    choose(&mut app, "Model, ", "GPT-6.2 Astra");
    say(&mut app, "Give it a title");
    let state = until(&mut app, "the end", are_over(1));
    assert!(answered(&state, "Added by Codex."), "{}", last(&state));
    assert_eq!(last(&state)["model"], "GPT-6.2 Astra");
    assert!(studio.film().contains("Harbour"));
    say(&mut app, "Install something");
    until(&mut app, "the request", asks);
    app.picture("agent-codex-asks");
    app.press("Deny");
    until(&mut app, "the no", are_over(2));
    say(&mut app, "More");
    let state = until(&mut app, "the limit", are_over(3));
    assert!(crate::studio::failed(&state), "{}", last(&state));
    assert!(app.says("Codex usage limit reached"));
    app.picture("agent-codex-limit");
    app.press("Switch model");
    app.press("Sonnet 5.6");
    assert_eq!(app.state()["chat"]["nextModel"], "Sonnet 5.6");
}

#[test]
fn pictures_and_clips_go_with_a_message() {
    let studio = Studio::new(&json!([[text("Like this one.")]]));
    let picture = studio.place.path().join("still frame.png");
    image::RgbaImage::from_pixel(64, 36, image::Rgba([40, 90, 160, 255]))
        .save(&picture)
        .unwrap();
    let mut app = studio.open();
    ready(&mut app);
    let at = field(&mut app);
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": [&picture] }));
    until(&mut app, "the picture", |state| {
        state["chat"]["chips"] == json!(["still frame.png"])
    });
    app.write("Match this at @0:00");
    app.key("return");
    app.picture("agent-attachments");
    app.key("return");
    let state = until(&mut app, "the answer", are_over(1));
    assert_eq!(last(&state)["chips"], json!(["still frame.png", "0:00"]));
    let sent = &studio.prompts()[0];
    assert_eq!(sent["images"].as_array().unwrap().len(), 1, "{sent}");
    let prompt = sent["prompt"].as_str().unwrap();
    assert!(prompt.contains("@0:00"), "{prompt}");
    let large = studio.place.path().join("large.png");
    fs::write(&large, vec![0; 6 * 1024 * 1024]).unwrap();
    let at = field(&mut app);
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": [&large] }));
    app.write("And this");
    app.key("return");
    until(&mut app, "the refusal", |state| {
        state["chat"]["refused"].to_string().contains("5 MB")
    });
    assert_eq!(draft(&mut app), "And this", "the words are lost");
    app.picture("agent-refused");
    assert_eq!(studio.prompts().len(), 1);
}

/// A project with a message that somebody wrote into it, for an agent that may do everything.
fn with_message_from_disk(first: &[Value]) -> Studio {
    let from_disk = [
        read(),
        edit("Add a title", &[title("Harbour", 0)]),
        text("From the disk."),
    ];
    let studio = Studio::new(&json!([first, from_disk]));
    let saved = json!({ "prompt": "From the project", "access": "auto" }).to_string();
    studio.keep(&AgentChange {
        fields: vec![(AgentField::Queued, Some(saved))],
        ..AgentChange::new(DEFAULT_AGENT_ID)
    });
    studio
}

#[test]
fn a_message_from_the_disk_waits_for_a_click() {
    let studio = with_message_from_disk(&[text("Mine.")]);
    let mut app = studio.open();
    until(&mut app, "the kept message", |state| {
        state["chat"]["queued"] == "From the project"
    });
    assert!(app.says("waits until you send it"));
    app.picture("agent-message-from-disk");
    say(&mut app, "Mine");
    until(&mut app, "mine", are_over(1));
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(studio.prompts().len(), 1, "it went out by itself");
    let before = studio.film();
    choose(&mut app, "What the agent may do", "Look only");
    app.press("Send now");
    let state = until(&mut app, "the kept one", are_over(2));
    assert_eq!(last(&state)["prompt"], "From the project");
    assert!(state["chat"]["queued"].is_null());
    assert_eq!(studio.film(), before, "it brought its own access along");
}

#[test]
fn a_new_message_takes_no_saved_one_along() {
    let studio = with_message_from_disk(&[text("Mine."), wait_long()]);
    let mut app = studio.open();
    until(&mut app, "the kept message", |state| {
        state["chat"]["queued"] == "From the project"
    });
    say(&mut app, "Mine");
    until(&mut app, "mine", |state| {
        turns(state)
            .last()
            .is_some_and(|turn| turn["text"] == "Mine.")
    });
    say(&mut app, "One more");
    let state = until(&mut app, "the reason", |state| {
        state["chat"]["refused"].is_string()
    });
    assert_eq!(state["chat"]["queued"], "From the project");
    assert_eq!(draft(&mut app), "One more", "the words are lost");
    app.picture("agent-saved-message-held");
    app.press("Send now");
    let state = until(&mut app, "the kept one", are_over(2));
    assert_eq!(turns(&state)[0]["status"], "Stopped");
    assert_eq!(last(&state)["prompt"], "From the project");
}

/// A turn as the TypeScript app and this one write it down.
fn old_turn(index: usize) -> TurnRecord {
    let id = format!("turn-{index}");
    let minute = |offset: usize| {
        let at = index * 2 + offset;
        let (day, hour) = (at / 1440, at / 60 % 24);
        format!(
            "2026-0{}-{:02}T{hour:02}:{:02}:00.000Z",
            1 + day / 28,
            1 + day % 28,
            at % 60
        )
    };
    let prompt = format!("Message number {index}");
    let answer = match index % 5 {
        0 => format!("{LONG}\n\nThat was number {index}."),
        _ => format!("Answer number {index}."),
    };
    let data = json!({
        "id": id, "prompt": prompt, "startedAt": minute(0), "finishedAt": minute(1),
        "status": "done", "edits": [], "seconds": 41,
        "items": [
            { "kind": "step", "text": "Read the project", "status": "done" },
            { "kind": "text", "text": answer },
        ],
    });
    TurnRecord {
        id,
        prompt,
        status: "done".into(),
        started_at: minute(0),
        finished_at: Some(minute(1)),
        start_revision: None,
        end_revision: None,
        data,
    }
}

fn with_long_chat() -> Studio {
    let studio = Studio::new(&json!([[slowly(LONG)]]));
    studio.keep(&AgentChange {
        turns: (0..1000).map(old_turn).collect(),
        ..AgentChange::new(DEFAULT_AGENT_ID)
    });
    studio
}

/// A thousand questions and a thousand answers.
#[test]
fn two_thousand_messages_scroll_and_rest() {
    let studio = with_long_chat();
    let mut app = studio.open();
    let state = until(&mut app, "all of them", |state| {
        state["chat"]["turns"]
            .as_array()
            .is_some_and(|it| it.len() == 1000)
    });
    assert_eq!(state["chat"]["follows"], true);
    assert_eq!(last(&state)["prompt"], "Message number 999");
    app.picture("agent-long");
    let at = app.place("Messages");
    drop(app);
    let mut app = studio.open();
    until(&mut app, "all of them", |state| {
        state["chat"]["turns"]
            .as_array()
            .is_some_and(|it| it.len() == 1000)
    });
    let scroll = |app: &mut App| {
        app.tell(json!({ "do": "frames", "count": 200, "x": at.0, "y": at.1, "down": 60 }))
    };
    let runs: Vec<Value> = (0..3).map(|_| scroll(&mut app)).collect();
    let p95 = |run: &Value| run["p95_ms"].as_f64().unwrap();
    let best = runs.iter().map(p95).fold(f64::INFINITY, f64::min);
    println!("2,000 messages, 95th percentile of a frame: {best} ms");
    if !cfg!(debug_assertions) {
        assert!(best < 8.0, "{runs:?}");
    }
    app.scroll(at, 600);
    assert_eq!(app.state()["chat"]["follows"], false);
    rests(&mut app);
}

/// The answers and the whole composer are above the timeline.
fn fits(app: &mut App) {
    let side = |node: &Value, name: &str| node[name].as_f64().unwrap();
    let timeline = timeline_top(app);
    for name in ["Deny", "Allow once", "Stop the agent", "Composer"] {
        let node = app.find(name).unwrap_or_else(|| panic!("no {name}"));
        let end = side(&node, "y") + side(&node, "height");
        assert!(
            end <= timeline,
            "{name} ends at {end}, the timeline begins at {timeline}"
        );
    }
}

#[test]
fn a_small_window_keeps_the_answer_and_the_box() {
    let long = format!("npm install {}", "left-pad ".repeat(120));
    let ask = json!([command(LINE), command(&long), text("Done.")]);
    let studio = Studio::new(&json!([ask]));
    let mut app = studio.open_at(NARROW);
    ready(&mut app);
    say(&mut app, "Install it");
    until(&mut app, "the request", asks);
    app.picture("agent-permission-small");
    fits(&mut app);
    app.press("Allow once");
    app.until("the long request", |app| app.says("left-pad left-pad"));
    app.picture("agent-permission-long");
    fits(&mut app);
    app.press("Allow once");
    until(&mut app, "the end", are_over(1));
}

#[test]
fn a_long_chat_that_rested_says_what_the_next_message_reads() {
    let studio = Studio::new(&json!([]));
    let context = json!({
        "used": 450_000, "window": 1_000_000, "systemTools": 40_000, "conversation": 400_000,
        "message": 10_000, "model": "claude-opus-5-5", "answeredAt": "2026-10-31T11:00:00.000Z",
    });
    studio.keep(&AgentChange {
        fields: vec![(AgentField::Context, Some(context.to_string()))],
        turns: (0..3).map(old_turn).collect(),
        ..AgentChange::new(DEFAULT_AGENT_ID)
    });
    let mut app = studio.open();
    ready(&mut app);
    let line = "The next message reads 450k tokens again";
    app.until("the line", |app| app.says(line));
    app.picture("agent-cold");
    rests(&mut app);
    app.press("Close");
    assert!(!app.says(line));
}

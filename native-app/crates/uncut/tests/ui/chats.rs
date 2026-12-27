//! What a person does around the answers: takes one edit back, finds an older chat again, pastes
//! files, chooses a model and leaves a request alone.

use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};
use uncut_store::history::{AgentChange, DEFAULT_AGENT_ID, TurnRecord};

use crate::agents::{command, decisions};
use crate::app::{App, At, middle};
use crate::real::Place;
use crate::studio::{
    Studio, answered, are_over, asks, choose, draft, edit, field, last, named, pointer, read,
    ready, say, title, turns, until,
};

fn text(words: &str) -> Value {
    json!({ "text": words })
}

/// The buttons that take one edit back, from the first edit on.
fn undos(app: &mut App) -> Vec<Value> {
    let is_one = |node: &Value| {
        let name = node["name"].as_str();
        node["role"] == "AXButton" && name.is_some_and(|it| it.starts_with("Undo this edit alone"))
    };
    app.tree().into_iter().filter(is_one).collect()
}

#[test]
fn one_edit_goes_back_alone_and_an_older_chat_is_there_after_a_restart() {
    let moved = json!({ "op": "move_item", "item": "boats", "start": 400 });
    let first = [
        read(),
        edit("Add the harbour", &[title("Harbour", 0)]),
        read(),
        edit("Add the boats", &[title("Boats", 200)]),
        read(),
        edit("Move the boats", &[moved]),
        text("Three edits."),
    ];
    let studio = Studio::new(&json!([first, [text("A new start.")]]));
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Give it titles");
    until(&mut app, "the end", are_over(1));
    app.press("Show edits");
    app.picture("chat-edits");
    let buttons = undos(&mut app);
    assert_eq!(buttons.len(), 3, "{buttons:?}");
    app.click(middle(&buttons[1]));
    app.until("why it stays", |app| {
        let help = undos(app)[1]["help"].to_string();
        help.contains("Unavailable. A later edit builds on this edit")
    });
    assert!(studio.film().contains("Boats"));
    app.picture("chat-edit-needed");
    let first = undos(&mut app)[0].clone();
    app.click(middle(&first));
    app.until("no harbour", |_| !studio.film().contains("Harbour"));
    assert!(studio.film().contains("Boats"));
    app.until("no second undo", |app| undos(app).len() == 2);
    app.picture("chat-edit-undone");

    app.press("New chat");
    until(&mut app, "an empty chat", |state| turns(state).is_empty());
    say(&mut app, "Something else");
    until(&mut app, "the second end", are_over(1));
    app.quit();
    let mut app = studio.open();
    ready(&mut app);
    until(&mut app, "both chats", |state| state["chat"]["chats"] == 2);
    app.press("More");
    app.press("Give it titles");
    let state = until(&mut app, "the older chat", |state| {
        last(state)["prompt"] == "Give it titles"
    });
    assert_eq!(last(&state)["edits"], 3);
    app.press("Show edits");
    assert_eq!(
        undos(&mut app).len(),
        2,
        "it was taken out before the restart"
    );
    assert!(!studio.film().contains("Harbour"));
}

fn png(studio: &Studio, name: &str) -> PathBuf {
    let path = studio.place.path().join(name);
    let shade = name.len() as u8 * 12;
    image::RgbaImage::from_pixel(64, 36, image::Rgba([40, shade, 160, 255]))
        .save(&path)
        .unwrap();
    path
}

#[test]
fn files_copied_in_finder_and_pictures_are_pasted_as_chips() {
    let studio = Studio::new(&json!([[text("Seen.")]]));
    let mut app = studio.open();
    ready(&mut app);
    let folder = studio.place.path().join("Brand assets");
    fs::create_dir(&folder).unwrap();
    let logo = png(&studio, "logo file.png");
    app.tell(json!({ "do": "paste", "paths": [&folder] }));
    app.tell(json!({ "do": "paste", "picture": &logo }));
    let at = field(&mut app);
    app.click(at);
    app.write("Use these");
    app.key("shift+return");
    app.write("in every title");
    let chips = app.state()["chat"]["chips"].clone();
    assert_eq!(chips, json!(["Brand assets", "Pasted picture"]));
    app.picture("chat-pasted");
    app.key("return");
    let state = until(&mut app, "the answer", are_over(1));
    assert!(answered(&state, "Seen."));
    assert_eq!(last(&state)["prompt"], "Use these\nin every title");
    let sent = &studio.prompts()[0];
    assert_eq!(sent["images"].as_array().unwrap().len(), 1, "{sent}");
    let prompt = sent["prompt"].as_str().unwrap();
    assert!(prompt.contains("Brand assets"), "{prompt}");
    assert!(
        prompt.contains(studio.place.path().to_str().unwrap()),
        "the agent can't find the folder: {prompt}"
    );

    for name in ["a.png", "bb.png", "ccc.png", "dddd.png", "eeeee.png"] {
        let picture = png(&studio, name);
        app.tell(json!({ "do": "paste", "picture": picture }));
    }
    say(&mut app, "All of them");
    let state = until(&mut app, "the limit", |state| {
        state["chat"]["refused"].is_string()
    });
    let refused = state["chat"]["refused"].as_str().unwrap();
    assert!(refused.contains('4'), "{refused}");
    assert_eq!(draft(&mut app), "All of them", "the words are lost");
    assert_eq!(studio.prompts().len(), 1);
}

#[test]
fn a_request_that_nobody_answers_is_a_no() {
    let line = "npm install left-pad";
    let plan = json!([[
        { "builtin": "Bash", "args": { "command": line }, "result": "ok" },
        text("Then without it."),
    ]]);
    let studio = Studio::new(&plan).with("UNCUT_APPROVAL_MS", "1500");
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Install it");
    until(&mut app, "the request", asks);
    let state = until(&mut app, "the end", are_over(1));
    assert_eq!(state["chat"]["requests"], json!([]));
    let decision = studio.results()[0]["decision"].clone();
    assert_eq!(decision["behavior"], "deny", "{decision}");
    app.picture("chat-request-timed-out");
}

#[test]
fn models_are_found_kept_at_the_top_and_chosen_by_key() {
    let studio = Studio::new(&json!([[text("Here.")]]));
    let mut app = studio.open();
    ready(&mut app);
    let at = field(&mut app);
    app.click(at);
    app.key("cmd+3");
    assert_eq!(app.state()["chat"]["nextModel"], "Fable 5.2");
    let model = named(&mut app, "Model, ");
    app.click(model);
    app.picture("chat-models-real");
    for letter in ["a", "s", "t", "r"] {
        app.key(letter);
    }
    app.key("return");
    assert_eq!(app.state()["chat"]["nextModel"], "GPT-6.2 Astra");
    choose(&mut app, "Model, ", "Keep GPT-6.2 Astra at the top");
    app.key("cmd+2");
    app.key("cmd+1");
    assert_eq!(app.state()["chat"]["nextModel"], "GPT-6.2 Astra");
    choose(&mut app, "Model, ", "Max effort");
    let model = named(&mut app, "Model, ");
    app.click(model);
    app.press("Older models");
    app.picture("chat-older-models");
    app.press("Opus 5.5");
    assert_eq!(app.state()["chat"]["nextModel"], "Opus 5.5");
    app.quit();
    let mut app = studio.open();
    ready(&mut app);
    let chat = app.state()["chat"].clone();
    assert_eq!(chat["nextModel"], "Opus 5.5", "the project forgot it");
    assert_eq!(chat["effort"], "Max");
}

fn turn_with_graphic_in_the_trash(studio: &Studio) -> TurnRecord {
    let trash = studio.place.film().join(".cache/trash/turn-old/graphics");
    fs::create_dir_all(&trash).unwrap();
    fs::write(trash.join("badge.js"), "export default () => null;").unwrap();
    let (started, finished) = ("2026-10-31T10:00:00.000Z", "2026-10-31T10:01:00.000Z");
    TurnRecord {
        id: "turn-old".into(),
        prompt: "Try a badge".into(),
        status: "done".into(),
        started_at: started.into(),
        finished_at: Some(finished.into()),
        start_revision: None,
        end_revision: None,
        data: json!({
            "id": "turn-old", "prompt": "Try a badge", "startedAt": started,
            "finishedAt": finished, "status": "done", "edits": [], "seconds": 60, "spend": 1.6,
            "items": [{ "kind": "text", "text": "I left the badge out." }],
            "cleanup": { "graphics": ["badge.js"], "tracks": [] },
        }),
    }
}

#[test]
fn a_graphic_that_was_cleaned_up_comes_back() {
    let studio = Studio::new(&json!([]));
    studio.keep(&AgentChange {
        turns: vec![turn_with_graphic_in_the_trash(&studio)],
        ..AgentChange::new(DEFAULT_AGENT_ID)
    });
    let mut app = studio.open();
    ready(&mut app);
    app.until("the note", |app| app.says("Cleaned up 1 unused graphic"));
    assert!(app.says("about $1.60 on your keys"));
    app.picture("chat-cleaned");
    app.press("Bring back");
    app.until("it is back", |app| app.says("Brought back"));
    let graphic = studio.place.film().join("graphics/badge.js");
    assert!(graphic.is_file(), "nothing came back");
}

#[test]
fn an_agent_shows_where_it_works_and_a_box_on_the_picture_goes_to_it() {
    let words = |start| edit("Add a title", &[title("Harbour", start)]);
    let look = json!({ "tool": "render_frames", "args": { "frames": [30, 90] } });
    let work = [
        read(),
        words(300),
        json!({ "sleep": 4000 }),
        look,
        json!({ "sleep": 60_000 }),
    ];
    let plan = json!([work, [text("Seen.")]]);
    let studio = Studio::new(&plan);
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Name the place");
    app.until("the title", |app| app.clip("harbour").is_some());
    app.picture_now("agent-changed");
    let lane = app.on_lane("V2", 0.0).1;
    app.until("its pointer on the lane", |app| {
        pointer(app).is_some_and(|at| (at.1 - lane).abs() < 40.0)
    });
    app.picture_now("agent-pointer");
    let picture = app.place("Preview");
    app.until("its pointer over the picture", |app| {
        pointer(app).is_some_and(|at| (at.1 - picture.1).abs() < 40.0)
    });
    app.picture("agent-looks");
    app.press("Stop the agent");
    until(&mut app, "the end", are_over(1));
    assert!(app.find("Editor works here").is_none());

    app.press("Point the agent at a part of the picture");
    let middle = app.place("Preview");
    let corner = At(middle.0 - 160.0, middle.1 - 90.0);
    app.drag(corner, middle, "");
    let chips = app.state()["chat"]["chips"].clone();
    assert_eq!(chips, json!(["Area at 0:00"]));
    app.picture("chat-area");
    app.write("What is this?");
    app.key("return");
    until(&mut app, "the answer", are_over(2));
    let sent = studio.prompts()[1]["prompt"].to_string();
    assert!(sent.contains("@Area at 0:00 = "), "{sent}");
    assert!(sent.contains("1920x1080 canvas"), "{sent}");
}

const TASKS: [&str; 6] = [
    "Find the best take",
    "Check the captions",
    "Read the brief",
    "Name the places",
    "Look for music",
    "Compare the cuts",
];

fn helper_calls(calls: &[(usize, &str, Value)], parent: Option<usize>) -> Value {
    let calls = calls.iter().map(|(id, name, input)| {
        json!({ "type": "tool_use", "id": format!("task-{id}"), "name": name, "input": input })
    });
    let content: Vec<Value> = calls.collect();
    json!({ "raw": {
        "type": "assistant",
        "parent_tool_use_id": parent.map(|parent| format!("task-{parent}")),
        "message": { "id": format!("m-{parent:?}"), "role": "assistant", "content": content },
    } })
}

fn helpers_end(ids: std::ops::Range<usize>) -> Value {
    let ends = ids.map(|id| {
        json!({ "type": "tool_result", "tool_use_id": format!("task-{id}"), "content": "Done." })
    });
    let content: Vec<Value> = ends.collect();
    json!({ "raw": { "type": "user", "message": { "role": "user", "content": content } } })
}

#[test]
fn helpers_have_small_pointers_until_they_are_done_and_a_name_opens_the_chat() {
    let tasks = TASKS.iter().enumerate();
    let tasks = tasks.map(|(id, task)| (id, "Task", json!({ "description": task })));
    let look = (10, "mcp__uncut__render_frames", json!({ "frames": [60] }));
    let plan = json!([[
        read(),
        edit("Add a title", &[title("Harbour", 300)]),
        helper_calls(&tasks.collect::<Vec<_>>(), None),
        helper_calls(&[look], Some(0)),
        { "sleep": 5000 },
        helpers_end(0..5),
        { "sleep": 60_000 },
    ]]);
    let studio = Studio::new(&plan);
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Work on it together");
    let shown = |app: &mut App| {
        let mut tasks = TASKS.to_vec();
        tasks.retain(|task| app.find(&format!("{task} works here")).is_some());
        tasks
    };
    let picture = app.place("Preview").1;
    app.until("one of them at the picture", |app| {
        let first = app.find("Find the best take works here");
        first.is_some_and(|node| (middle(&node).1 - picture).abs() < 40.0)
    });
    assert_eq!(shown(&mut app), TASKS[..4]);
    app.picture_now("agent-helpers");
    app.until("the last one alone", |app| shown(app) == TASKS[5..]);

    app.tell(json!({ "do": "menu", "menu": "View", "item": "Chat" }));
    app.until("no chat", |app| app.state()["panels"]["chat"] == 0.0);
    app.wait();
    let name = pointer(&mut app).unwrap();
    app.click(name);
    app.until("its chat", |app| {
        app.state()["panels"]["chat"].as_f64() > Some(0.0)
    });
    assert!(app.says("Work on it together"));
}

#[test]
fn always_ends_the_asking_and_the_words_of_the_chat_can_be_selected() {
    let folder = || command("mkdir titles");
    let plan = json!([
        [folder(), text("There is a folder.")],
        [folder(), text("It is still there.")]
    ]);
    let studio = Studio::new(&plan);
    let mut app = studio.open();
    ready(&mut app);
    choose(&mut app, "What the agent may do", "Ask first");
    say(&mut app, "Make a folder for the titles");
    until(&mut app, "the request", asks);
    app.picture("chat-always");
    app.press("Always for this session");
    until(&mut app, "the end", are_over(1));
    say(&mut app, "Once more");
    until(&mut app, "the second end", are_over(2));
    let decided = decisions(&studio);
    let is_allowed = |it: &Value| it["behavior"] == "allow";
    assert!(decided.len() == 2 && decided.iter().all(is_allowed));

    let bubble = app.find_role("AXGroup", "You: Make a folder for the titles");
    let at = middle(&bubble);
    app.double_click(at);
    let word = app.state()["textSelected"].to_string();
    assert!(
        "Make a folder for the titles".contains(word.trim_matches('"')) && word.len() > 2,
        "{word}"
    );
    app.right_click(at);
    assert!(app.find("Copy").is_some());
    app.picture("chat-text-selected");
}

/// The path on a card that ends with a name.
fn asked_for(app: &mut App, end: &str) -> String {
    let tree = app.tree();
    let mut names = tree.iter().filter_map(|it| it["name"].as_str());
    let name = names.find(|it| it.starts_with('/') && it.ends_with(end));
    name.unwrap_or_else(|| panic!("no path ends with {end}"))
        .to_string()
}

#[test]
fn an_agent_asks_before_it_exports_and_before_it_sees_a_file_outside_the_project() {
    let place = Place::new();
    let shot = place.clip("reference.mp4", 2);
    let tool = |name: &str, args: Value| json!({ "tool": name, "args": args });
    let plan = json!([[
        read(),
        edit("Add the harbour", &[title("Harbour", 0)]),
        tool(
            "export_video",
            json!({ "preset": "draft", "name": "teaser" })
        ),
        tool("reference_frames", json!({ "path": shot })),
        text("It is exported."),
    ]]);
    let studio = Studio::new(&plan);
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Look at the reference");
    until(&mut app, "the export", asks);
    let output = asked_for(&mut app, "teaser.mp4");
    app.picture("chat-export-asks");
    app.press("Allow once");
    until(&mut app, "the reference", |state| {
        asks(state) && state["chat"]["requests"][0] != "Export the video"
    });
    assert!(PathBuf::from(&output).is_file(), "{output}");
    app.picture("chat-reference-asks");
    app.press("Deny");
    until(&mut app, "the end", are_over(1));
    let told = studio.results().last().unwrap().to_string();
    assert!(told.contains("the user said no"), "{told}");
}

#[test]
fn an_export_the_user_wants_needs_no_card_in_a_folder_they_named_or_the_usual_one() {
    let export = |args: Value| json!([{ "tool": "export_video", "args": args }, text("Saved.")]);
    let place = Place::new();
    let home = place.path().join("home");
    let [movies, named, private] = ["Movies", "look-film", "Private"].map(|it| home.join(it));
    for folder in [&movies, &named, &private] {
        fs::create_dir_all(folder).unwrap();
    }
    let plan = json!([
        [
            read(),
            edit("Add the harbour", &[title("Harbour", 0)]),
            { "tool": "export_video", "args": { "preset": "draft", "name": "first" } },
            text("Saved."),
        ],
        export(json!({ "preset": "draft", "folder": named, "name": "coast.mp4" })),
        export(json!({ "preset": "draft", "folder": private, "name": "secret" })),
        export(json!({ "preset": "draft", "folder": "Movies", "name": "unasked" })),
    ]);
    let studio = Studio::at(place, &plan).with("HOME", home.to_str().unwrap());
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Add a title, then export it");
    until(&mut app, "the first export", are_over(1));
    assert!(movies.join("first.mp4").is_file());
    let wish = format!("Export it to {}/coast.mp4", named.display());
    say(&mut app, &wish);
    until(&mut app, "the second export", are_over(2));
    assert!(named.join("coast.mp4").is_file());
    app.picture("chat-exports-without-a-card");

    say(&mut app, "Export one more");
    until(&mut app, "a card for the folder nobody named", asks);
    app.picture("chat-export-to-an-unnamed-folder-asks");
    app.press("Deny");
    until(&mut app, "the third end", are_over(3));
    say(&mut app, "Is it any good?");
    until(&mut app, "a card for the export nobody wanted", asks);
    app.press("Deny");
    until(&mut app, "the last end", are_over(4));
    assert!(!private.join("secret.mp4").exists() && !movies.join("unasked.mp4").exists());
}

#[test]
fn a_stretch_goes_to_the_chat_and_is_flagged_until_it_is_good() {
    let mut app = App::film();
    let end = app.on_lane("V1", 150.0);
    let ruler = middle(&app.find_role("AXSlider", "Playhead"));
    let (from, to) = (At(end.0 - 60.0, ruler.1), At(end.0, ruler.1));
    app.drag(from, to, "cmd+shift");
    let inside = At(end.0 - 20.0, ruler.1);
    app.right_click(inside);
    app.press("Mark In to Out as not OK");
    let flag = named(&mut app, "Redo from");
    app.picture("chat-stretch-flagged");
    app.right_click(flag);
    app.press("Add to chat");
    assert_eq!(app.state()["chat"]["chips"].as_array().unwrap().len(), 1);
    app.right_click(flag);
    app.press("Mark as OK");
    let tree = app.tree();
    let is_flag = |it: &Value| {
        it["name"]
            .as_str()
            .is_some_and(|it| it.starts_with("Redo from"))
    };
    assert!(!tree.iter().any(is_flag));
    app.picture("chat-stretch");
}

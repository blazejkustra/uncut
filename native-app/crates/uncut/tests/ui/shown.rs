//! What an agent points at reaches the user, and nobody is torn away from their work for it.

use serde_json::{Value, json};

use crate::app::App;
use crate::studio::{Studio, are_over, edit, named, read, ready, say, title, until};

const AGENT: [u8; 4] = [0xe6, 0xb8, 0x4a, 0xff];

fn show(what: Value) -> Value {
    json!({ "tool": "ui_show", "args": what })
}

fn is_at(app: &mut App, frame: f64, selected: &Value) -> bool {
    let state = app.state();
    state["frame"] == frame && state["selected"] == *selected
}

/// It shows at once.
fn add_agent(app: &mut App) {
    let switch = named(app, "Agent, ");
    app.click(switch);
    app.press("New agent");
    app.press("Graphics");
    app.wait();
    app.key("return");
    until(app, "the other agent", |state| state["chat"]["agents"] == 2);
}

#[test]
fn a_pill_leads_to_what_the_agent_changed_and_follow_agent_goes_there_by_itself() {
    let titles = [title("Harbour", 300), title("Boats", 420)];
    let studio = Studio::new(&json!([
        [
            read(),
            edit("Add titles", &titles),
            show(json!({ "select": ["harbour"], "panel": "checks" })),
            { "sleep": 2500 },
            { "text": "There." },
        ],
        [
            { "tool": "format_change", "args": { "format": "9:16", "where": "here" } },
            show(json!({ "frame": 300 })),
            { "text": "It is vertical." },
        ],
        [{ "sleep": 3500 }, show(json!({ "select": ["boats"] })), { "text": "And there." }],
    ]));
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Add titles");
    let pill = "Agent changed 0:10 to 0:12. Go there";
    app.until("the pill", |app| app.says(pill));
    until(&mut app, "the end", are_over(1));
    assert!(is_at(&mut app, 0.0, &json!([])));
    let pill = "Agent changed 2 places. Go there";
    app.until("the whole turn", |app| app.says(pill));
    assert!(app.state()["panels"]["inspector"].as_f64() > Some(0.0));
    assert!(app.says("Check again"));
    app.picture("agent-change");
    app.press(pill);
    assert!(is_at(&mut app, 300.0, &json!([])));
    assert!(!app.says(pill));

    say(&mut app, "Make this vertical");
    until(&mut app, "the vertical film", are_over(2));
    let pill = "Agent changed the whole film. Go there";
    app.until("the whole film", |app| app.says(pill));
    app.picture("agent-changed-film");
    app.press("History");
    app.picture("agent-changed-history");
    app.key("cmd+z");
    app.until("the next edit", |app| !app.says(pill));

    app.press("Follow agent");
    say(&mut app, "And the boats?");
    until(&mut app, "the last end", are_over(3));
    app.until("the boats", |app| is_at(app, 420.0, &json!(["boats"])));
    assert!(!app.says("Agent changed 0:14 to 0:16. Go there"));
}

/// How much of the upper edge of the first title on the timeline has the agent's colour.
fn outlined(app: &mut App) -> f64 {
    let state = app.state_now();
    let read = |value: &Value| value.as_f64().unwrap();
    let Some(clip) = state["lanes"][0]["clips"][0].as_object() else {
        return 0.0;
    };
    let pixels = app.pixels();
    let density = f64::from(pixels.width()) / read(&state["window"][0]);
    let left = read(&state["lanesAt"][0]) + read(&clip["start"]) * read(&state["perFrame"]);
    let wide = read(&clip["duration"]) * read(&state["perFrame"]);
    let top = read(&state["lanesAt"][1]) + read(&state["lanesTop"][0][0]);
    let across = (1..20).map(|step| left + wide * f64::from(step) / 20.0);
    let has_line = |x: f64| {
        (0..16).any(|down| {
            let y = top + f64::from(down) / 2.0;
            let pixel = pixels.get_pixel((x * density) as u32, (y * density) as u32);
            let away = pixel.0.iter().zip(AGENT).map(|(a, b)| a.abs_diff(b));
            away.max() < Some(24)
        })
    };
    across.filter(|x| has_line(*x)).count() as f64 / 19.0
}

#[test]
fn what_an_agent_changed_is_outlined_for_a_moment() {
    let turn = [
        read(),
        edit("Add a title", &[title("Harbour", 0)]),
        json!({ "sleep": 2500 }),
        json!({ "text": "There." }),
    ];
    let studio = Studio::new(&json!([turn]));
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Name the place");
    app.until("the outline", |app| outlined(app) > 0.8);
    app.picture_now("agent-outline");
    app.until("no outline", |app| outlined(app) < 0.3);
    assert_eq!(app.state_now()["lanes"][0]["clips"][0]["id"], "harbour");
}

#[test]
fn an_agent_that_finished_out_of_sight_is_marked_until_it_is_opened() {
    let studio = Studio::new(&json!([[{ "sleep": 1500 }, { "text": "Sorted." }]]));
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Sort the footage");
    add_agent(&mut app);
    app.until("the mark", |app| app.says("Editor has finished"));
    app.picture("agent-finished");
    app.press("Editor has finished");
    assert_eq!(app.state()["chat"]["agent"], "Editor");
    assert!(!app.says("Editor has finished"));
}

#[test]
fn a_turn_of_any_agent_is_undone_in_history() {
    let turn = [read(), edit("Add a title", &[title("Harbour", 0)])];
    let studio = Studio::new(&json!([turn]));
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Name the place");
    until(&mut app, "the end", are_over(1));
    add_agent(&mut app);
    app.press("Inspector");
    app.press("History");
    app.press("Undo turn, Name the place");
    app.until("no title", |_| !studio.film().contains("Harbour"));
    app.until("the way back", |app| app.says("Redo turn, Name the place"));
    app.picture("history-turn");
}

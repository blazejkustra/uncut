//! What the chat says when the agent can't work or stops in the middle, and the way on from there.

use serde_json::{Value, json};

use crate::app::App;
use crate::studio::{Studio, answered, are_over, choose, draft, failed, last, ready, say, until};

fn text(words: &str) -> Value {
    json!({ "text": words })
}

/// Claude Code that isn't signed in: it answers its own questions and fails every message.
fn signed_out(studio: &Studio) -> String {
    let result = json!({ "type": "result", "subtype": "success", "is_error": true,
        "result": "Not logged in · Please run /login", "session_id": "s" });
    let lines = format!(
        r#"case "$1 $2" in
  "--version "*) echo "2.1.0 (Claude Code)"; exit 0;;
  "auth status") echo '{{"loggedIn": false, "authMethod": "none"}}'; exit 1;;
esac
exec "{}" -e '
  const lines = require("node:readline").createInterface({{ input: process.stdin }});
  lines.on("line", (line) => {{
    const said = JSON.parse(line);
    if (said.type === "control_request") {{
      const response = {{ subtype: "success", request_id: said.request_id, response: {{}} }};
      console.log(JSON.stringify({{ type: "control_response", response }}));
    }}
    if (said.type === "user") console.log(process.argv[1]);
  }});
' '{result}'"#,
        node()
    );
    studio.program("claude-signed-out", &lines)
}

pub fn node() -> String {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut folders = std::env::split_paths(&path);
    let found = folders.find_map(|folder| {
        let program = folder.join("node");
        program.is_file().then_some(program)
    });
    found.expect("Node is installed").display().to_string()
}

#[test]
fn without_a_program_it_says_how_to_get_one() {
    let studio = Studio::new(&json!([]))
        .with("UNCUT_CLAUDE", "/nowhere/claude")
        .with("UNCUT_CODEX", "/nowhere/codex");
    let mut app = studio.open();
    ready(&mut app);
    app.until("the lack", |app| {
        app.says("Claude Code isn't on this Mac yet.")
    });
    app.picture("lack-no-program");
    say(&mut app, "Give it a title");
    let state = until(&mut app, "a plain no", |state| {
        failed(state) || state["chat"]["refused"].is_string()
    });
    app.picture("lack-no-program-sent");
    if state["chat"]["refused"].is_string() {
        assert_eq!(draft(&mut app), "Give it a title");
    }
    app.press("Set up");
    assert_eq!(app.state()["page"], "Agent");
    assert!(app.find("Claude Code, Not on this Mac").is_some());
    assert!(app.says("Run this in Terminal: curl"));
}

#[test]
fn signed_out_it_says_how_to_sign_in() {
    let studio = Studio::new(&json!([]));
    let program = signed_out(&studio);
    let studio = studio.with("UNCUT_CLAUDE", &program);
    let mut app = studio.open();
    ready(&mut app);
    app.until("the lack", |app| app.says("Claude Code is signed out."));
    app.picture("lack-signed-out");
    say(&mut app, "Give it a title");
    let state = until(&mut app, "a plain no", are_over(1));
    assert!(failed(&state), "{}", last(&state));
    assert!(app.says("Claude Code isn't signed in"));
    app.picture("lack-signed-out-sent");
    app.press("Sign in");
    assert_eq!(app.state()["page"], "Agent");
    app.until("the command", |app| {
        app.says("Run this in Terminal: claude auth login")
    });
    app.picture("lack-sign-in-page");
}

/// Sends one message to an agent that fails, and one more with the button that helps.
fn recovers(plan: &Value, says: &str, picture: &str, tries_again: impl Fn(&mut App)) {
    let studio = Studio::new(plan);
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Give it a title");
    let state = until(&mut app, "the failure", are_over(1));
    assert!(failed(&state), "{}", last(&state));
    assert!(app.says(says), "{}", last(&state));
    app.picture(picture);
    tries_again(&mut app);
    let state = until(&mut app, "the answer", are_over(2));
    assert_eq!(last(&state)["status"], "Done");
    assert_eq!(last(&state)["prompt"], "Give it a title");
    assert!(answered(&state, "Better now."), "{}", last(&state));
}

fn again(app: &mut App) {
    app.press("Try again");
}

#[test]
fn a_crash_in_the_middle_of_an_answer_can_be_tried_again() {
    let half = json!([text("I started with the opening"), { "crash": true }]);
    let plan = json!([half, [text("Better now.")]]);
    recovers(&plan, "Claude Code", "lack-crash", again);
}

#[test]
fn without_a_network_it_says_so_and_goes_on_later() {
    let down = json!([{ "result": {
        "subtype": "success", "is_error": true,
        "result": "API Error: Unable to connect to API (ConnectionRefused)",
    } }]);
    let plan = json!([down, [text("Better now.")]]);
    recovers(&plan, "Unable to connect", "lack-no-network", again);
}

#[test]
fn an_overloaded_service_is_named() {
    let busy = json!([{ "result": {
        "subtype": "success", "is_error": true, "api_error_status": 529, "result": "Overloaded",
    } }]);
    let plan = json!([busy, [text("Better now.")]]);
    recovers(&plan, "Claude API is overloaded", "lack-overloaded", again);
}

#[test]
fn a_reached_limit_offers_another_model() {
    let reset = jiff::Timestamp::now().as_second() + 2 * 3600;
    let full = json!([
        { "raw": { "type": "rate_limit_event", "rate_limit_info": {
            "status": "rejected", "rateLimitType": "five_hour", "resetsAt": reset,
        } } },
        { "sleep": 1500 },
        { "result": {
            "subtype": "success", "is_error": true, "api_error_status": 429,
            "result": "Limit reached",
        } },
    ]);
    let studio = Studio::new(&json!([full, [text("Better now.")]]));
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Give it a title");
    until(&mut app, "the pause", |state| {
        state["chat"]["trouble"]
            .to_string()
            .contains("paused until")
    });
    app.picture_now("lack-limit-paused");
    let state = until(&mut app, "the end", are_over(1));
    assert!(failed(&state), "{}", last(&state));
    assert!(app.says("Claude usage limit reached"));
    app.picture("lack-limit");
    app.press("Switch model");
    app.press("GPT-6.2 Astra");
    choose(&mut app, "What the agent may do", "Auto");
    say(&mut app, "Give it a title");
    let state = until(&mut app, "the answer of Codex", are_over(2));
    assert!(answered(&state, "Better now."), "{}", last(&state));
}

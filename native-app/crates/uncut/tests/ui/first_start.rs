//! The first start: what is missing on this Mac, one press to get it, and the way back to it.

use std::fs;

use serde_json::{Value, json};

use crate::app::App;
use crate::settings::{at_page, is_on};
use crate::studio::{Studio, into_sight, path_text, reach, ready};

const SIGNED_IN: &str = r#"case "$1 $2" in
  "--version "*) echo "2.1.0 (Claude Code)";;
  "auth status") echo '{"loggedIn": true, "authMethod": "claude.ai", "subscriptionType": "max"}';;
esac"#;

const BY_KEY: &str = r#"case "$1 $2" in
  "--version "*) echo "2.1.0 (Claude Code)";;
  "auth status") [ "$ANTHROPIC_API_KEY" = made-up ] && echo '{"loggedIn": true, "authMethod": "api_key"}';;
esac"#;

fn set_up(app: &mut App) {
    app.tell(json!({ "do": "menu", "menu": "Help", "item": "Set Up Uncut…" }));
    app.wait();
}

#[test]
fn it_goes_through_what_is_missing_and_comes_back_from_the_help_menu() {
    let mut app = App::start(&["--setup", "first"]);
    app.until("the first start", |app| app.find("Skip setup").is_some());
    app.picture("first-start-agent");
    app.press("Install Claude Code");
    assert!(app.says_now("Follow it in Terminal"));
    app.until("the agent", |app| app.find("Install Claude Code").is_none());
    app.press("Next");
    app.picture("first-start-tools");
    assert!(app.find("Install FFmpeg").is_some());
    app.press("Next");
    app.picture("first-start-ready");
    assert!(app.says("Still missing: FFmpeg."));
    app.press("Back");
    app.press("Install FFmpeg");
    app.until("FFmpeg", |app| app.find("Install FFmpeg").is_none());
    app.press("Next");
    assert!(!app.says("Still missing"));
    app.press("Start");
    assert_eq!(app.state()["sheet"], false);
    set_up(&mut app);
    app.picture("first-start-again");
    app.press("Skip setup");
    assert_eq!(app.state()["sheet"], false);
}

#[test]
fn it_shows_once_on_a_new_mac_and_says_what_is_really_there() {
    let studio = Studio::new(&json!([])).with("UNCUT_FIRST_START", "1");
    let claude = studio.program("claude-signed-in", SIGNED_IN);
    let studio = studio
        .with("UNCUT_CLAUDE", &claude)
        .with("UNCUT_CODEX", "/nowhere/codex");
    let mut app = studio.welcome();
    app.until("the first start", |app| app.find("Skip setup").is_some());
    app.until("Claude Code", |app| {
        !app.says("Claude Code, Looking for it")
    });
    app.picture("first-start-real");
    assert!(!app.says("Sign in to Claude Code"));
    app.press("Install Codex");
    let command = studio.place.data().join("setup/codex.command");
    app.until("the command", |_| command.is_file());
    let command = fs::read_to_string(&command).unwrap();
    assert!(command.contains("npm install -g @openai/codex"));
    app.press("Next");
    app.until("FFmpeg", |app| !app.says("FFmpeg, Looking for it"));
    app.picture("first-start-real-tools");
    app.press("Next");
    app.press("Start");
    drop(app);
    let kept = fs::read_to_string(studio.place.data().join("settings.json")).unwrap();
    let kept: Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(kept["onboarded"], true);
    let mut app = studio.welcome();
    app.until("the agent", |app| app.says("is ready"));
    assert_eq!(app.state()["sheet"], false);
}

#[test]
fn usage_is_told_until_it_is_turned_off_and_crashes_only_when_asked_for() {
    let studio = Studio::new(&json!([]))
        .with("UNCUT_FIRST_START", "1")
        .with("UNCUT_TELEMETRY_ENDPOINT", "http://127.0.0.1:9/v1/logs")
        .with("UNCUT_TELEMETRY_TOKEN", "made-up");
    let mut app = studio.welcome();
    app.until("the first start", |app| app.find("Skip setup").is_some());
    app.press("Next");
    app.press("Next");
    assert!(app.says("Uncut sends anonymous usage counts"));
    app.picture("first-start-usage");
    app.press("Start");
    let (usage, crashes) = ("Send anonymous usage data", "Send crash reports");
    at_page(&mut app, "Privacy");
    assert!(is_on(&mut app, usage) && !is_on(&mut app, crashes));
    app.press(usage);
    app.press(crashes);
    app.picture("privacy");
    drop(app);
    let mut app = studio.welcome();
    at_page(&mut app, "Privacy");
    assert!(!is_on(&mut app, usage) && is_on(&mut app, crashes));
}

/// The Dock gives an app neither the user's `PATH` nor their variables.
#[test]
fn opened_from_the_dock_it_finds_what_the_login_shell_finds() {
    let studio = Studio::new(&json!([]));
    let home = studio.place.path().join("home");
    fs::create_dir_all(home.join("Movies")).unwrap();
    let shell = "export PATH=$HOME/..:$PATH\nexport ANTHROPIC_API_KEY=made-up\n";
    fs::write(home.join(".zshrc"), shell).unwrap();
    studio.program("claude", BY_KEY);
    let studio = studio
        .with("HOME", &path_text(&home))
        .with("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .with("SHELL", "/bin/zsh")
        .with("UNCUT_SHELL_ENV", "")
        .with("UNCUT_CLAUDE", "")
        .with("UNCUT_CODEX", "/nowhere/codex");
    let mut app = studio.welcome();
    at_page(&mut app, "Agent");
    app.until("the key of the shell", |app| {
        app.says("Claude Code, Signed in with ANTHROPIC_API_KEY from your shell")
    });
    app.picture("agent-from-the-dock");
}

#[test]
fn a_plugin_made_from_the_guide_gives_a_look_and_an_effect() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    ready(&mut app);
    at_page(&mut app, "Plugins");
    let guide = "Read how to make a plugin";
    reach(&mut app, guide, 540.0);
    app.press(guide);
    app.picture("plugin-guide");
    app.press("Make one");
    app.write("Late evening");
    app.press("Who makes it");
    app.write("Harbour");
    app.press("Folder for the plugin");
    app.write(&path_text(&studio.place.path()));
    app.picture("plugin-make");
    app.press("Make");
    app.until("its files", |app| app.says("harbour-late-evening is ready"));
    let made = studio.place.path().join("harbour-late-evening");
    assert!(made.join("uncut.module.json").is_file());
    app.picture("plugin-made");
    app.press("Add to Uncut");
    app.until("what it asks", |app| app.find("Allow").is_some());
    app.picture("plugin-made-asks");
    assert!(app.says("Colour looks: Late sun"));
    app.press("Allow");
    app.until("on", |app| app.find("Allow").is_none());
    app.press("All plugins");
    assert!(app.says("Adds 1 text look, 1 component"));
    app.picture("plugin-made-on");
    app.key("escape");

    let shot = studio.place.clip("harbour.mp4", 3);
    crate::real::import(&mut app, &[&shot]);
    app.press("Add harbour.mp4 to the end of the main track");
    app.wait();
    app.press("Effects");
    crate::effects::show_group(&mut app, "All effects", "Looks");
    app.until("the look", |app| app.find("Late sun").is_some());
    let edge = crate::studio::timeline_top(&mut app) - 40.0;
    into_sight(&mut app, "Late sun", crate::app::At(150.0, 280.0), edge);
    app.press("Late sun");
    app.until("the look on the clip", |_| {
        let mut all = crate::effects::effects(&studio).into_iter();
        all.any(|it| it["params"]["custom"]["adjust"]["temperature"] == 0.25)
    });
    app.picture("plugin-look");
    crate::effects::show_group(&mut app, "Looks", "Shaders");
    into_sight(&mut app, "Soft edges", crate::app::At(150.0, 280.0), edge);
    app.press("Soft edges");
    app.until("the effect on the clip", |_| {
        let mut all = crate::effects::effects(&studio).into_iter();
        all.any(|it| it["params"]["name"] == "Soft edges")
    });
    app.picture("plugin-effect");
}

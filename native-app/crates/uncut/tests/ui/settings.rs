//! The Settings window, and what it changes in the editor.

use serde_json::{Value, json};

use crate::app::App;

pub fn at_page(app: &mut App, page: &str) {
    app.key("cmd+,");
    app.press(page);
    assert_eq!(app.state()["page"], page);
}

fn kept(app: &mut App) -> Value {
    app.state()["preferences"].clone()
}

pub fn is_on(app: &mut App, switch: &str) -> bool {
    app.find_role("AXCheckBox", switch)["value"] == "1"
}

#[test]
fn it_opens_once_from_the_keyboard_the_menu_and_the_welcome_screen() {
    let mut app = App::start(&["--sample", "welcome", "--size", "1440x900"]);
    app.picture("welcome-1440");
    app.press("Settings");
    assert_eq!(app.state()["page"], "General");
    app.key("cmd+,");
    app.tell(json!({ "do": "menu", "menu": "Uncut", "item": "Agents and Setup…" }));
    assert_eq!(app.state()["page"], "Agent");
    assert_eq!(app.tell(json!({ "do": "windows" })), 2);
    app.key("escape");
    assert_eq!(app.tell(json!({ "do": "windows" })), 1);
    app.key("cmd+,");
    app.key("cmd+w");
    assert_eq!(app.tell(json!({ "do": "windows" })), 1);
}

#[test]
fn its_pages_go_by_click_and_by_arrow() {
    let mut app = App::film();
    at_page(&mut app, "Editing");
    app.picture("settings-editing");
    app.focus("AXTabGroup", "Pages");
    app.key("down");
    assert_eq!(app.state()["page"], "Agent");
    app.key("up");
    app.key("up");
    app.key("up");
    assert_eq!(app.state()["page"], "General");
    app.picture("settings-general");
    app.tell(json!({ "do": "resize", "width": 640, "height": 480 }));
    app.press("Agent");
    app.picture("settings-agent-640");
}

#[test]
fn a_search_finds_rows_of_every_page() {
    let mut app = App::film();
    app.key("cmd+,");
    app.key("cmd+f");
    app.write("length photo");
    assert!(app.find("Photo length").is_some());
    assert!(app.find("Snapping").is_none());
    app.key("cmd+a");
    app.write("key");
    assert!(app.find("Add key for Google").is_some());
    app.picture("settings-search");
    app.key("cmd+a");
    app.write("zebra");
    assert!(
        app.find("No setting is called that. Try another word.")
            .is_some()
    );
    app.key("escape");
    assert!(app.find("Reset panel sizes").is_some());
}

/// In a debug build two rows with one id for VoiceOver end the app.
#[test]
fn a_search_that_finds_nearly_everything_names_it_all() {
    let mut app = App::film();
    app.key("cmd+,");
    app.press("Search settings");
    app.write("a");
    for row in ["Snapping", "Reset panel sizes"] {
        assert!(app.find(row).is_some(), "{row}");
    }
}

#[test]
fn snapping_is_one_setting_with_the_button_of_the_timeline() {
    let mut app = App::film();
    at_page(&mut app, "Editing");
    assert!(is_on(&mut app, "Snapping"));
    app.press("Snapping");
    assert!(!is_on(&mut app, "Snapping"));
    app.key("escape");
    assert_eq!(app.state()["snapping"], false);
    app.press("Snapping");
    assert_eq!(app.state()["snapping"], true);
    at_page(&mut app, "Editing");
    assert!(is_on(&mut app, "Snapping"));
}

fn write_number(app: &mut App, name: &str, words: &str) {
    app.focus("AXIncrementor", name);
    let field = app.find_role("AXIncrementor", name);
    app.double_click(crate::app::middle(&field));
    app.click(crate::app::middle(&field));
    app.key("cmd+a");
    app.write(words);
    app.key("return");
}

#[test]
fn a_photo_has_the_length_of_the_settings() {
    let mut app = App::film();
    at_page(&mut app, "Editing");
    for (name, field) in [
        ("Photo length", "photoSeconds"),
        ("Text length", "textSeconds"),
    ] {
        for (words, seconds) in [("900", 60.0), ("0.1", 0.5)] {
            write_number(&mut app, name, words);
            assert_eq!(kept(&mut app)[field], seconds);
        }
    }
    write_number(&mut app, "Photo length", "5");
    app.focus("AXIncrementor", "Photo length");
    app.key("up");
    app.key("up");
    assert_eq!(kept(&mut app)["photoSeconds"], 6.0);
    app.key("escape");
    app.key("end");
    let at = app.place("Viewer");
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": ["/tmp/harbour.jpg"] }));
    let library = app.place("Blue hour, 1:02");
    app.scroll(library, -200);
    let tile = app.place("harbour");
    app.click(tile);
    app.press("Add harbour to the end of the main track");
    let state = app.state();
    let clips = state["lanes"][1]["clips"].as_array().unwrap();
    let photo = clips.iter().find(|clip| clip["name"] == "harbour").unwrap();
    assert_eq!(photo["duration"], 180.0);
}

#[test]
fn a_new_text_and_a_new_transition_have_the_lengths_of_the_settings() {
    let mut app = App::film();
    at_page(&mut app, "Editing");
    app.focus("AXIncrementor", "Text length");
    app.key("up");
    app.key("up");
    app.press("Transition length, Each transition's own");
    app.press("1.50 s");
    app.picture("settings-editing");
    assert_eq!(kept(&mut app)["transitionSeconds"], 1.5);
    app.key("escape");
    app.key("end");
    app.press("Titles");
    app.press("Add big title at the playhead");
    assert_eq!(app.state()["item"]["duration"], 120);
    app.press("Inspector");
    let next = app.on_lane("V1", 150.0);
    app.click(next);
    app.until("in sight", |app| {
        app.scroll(crate::app::At(930.0, 300.0), -300);
        app.find("Type, None").is_some()
    });
    app.press("Type, None");
    app.press("Crossfade");
    let transition = app.state()["item"]["transitionIn"].clone();
    assert_eq!(transition["duration"], 45);
    let mut last = "1.50 s";
    for (length, frames) in [("0.25 s", 8), ("0.50 s", 15), ("1.00 s", 30)] {
        app.key("cmd+z");
        at_page(&mut app, "Editing");
        app.press(&format!("Transition length, {last}"));
        app.press(length);
        app.key("escape");
        app.press("Type, None");
        app.press("Crossfade");
        let transition = app.state()["item"]["transitionIn"].clone();
        assert_eq!(transition["duration"], frames, "{length}");
        last = length;
    }
}

#[test]
fn a_preset_changes_the_keys_of_the_editor() {
    let mut app = App::film();
    at_page(&mut app, "Shortcuts");
    app.picture("settings-shortcuts");
    app.press("Preset, Uncut");
    app.press("DaVinci Resolve");
    assert_eq!(kept(&mut app)["keymap"]["preset"], "resolve");
    app.key("escape");
    app.key("b");
    assert_eq!(app.state()["tool"], "Blade");
}

#[test]
fn a_key_right_after_a_control_goes_away_is_heard() {
    let mut app = App::film();
    at_page(&mut app, "Shortcuts");
    give(&mut app, "Space, change the key for play or pause", "x");
    app.focus("AXButton", "Back to Space for play or pause");
    app.key("return");
    app.key("cmd+f");
    app.write("photo length");
    assert!(app.find("Photo length").is_some());
    app.key("escape");
    app.focus("AXButton", "Preset, Uncut");
    for key in ["return", "down", "return", "escape"] {
        app.key(key);
    }
    assert_eq!(app.tell(json!({ "do": "windows" })), 1);
    app.key("cmd+,");
    assert_ne!(kept(&mut app)["keymap"]["preset"], "uncut");
}

fn give(app: &mut App, button: &str, key: &str) {
    app.press(button);
    assert_eq!(app.state()["listens"], true);
    app.key(key);
    assert_eq!(app.state()["listens"], false);
}

#[test]
fn a_new_key_works_at_once_and_goes_back() {
    let mut app = App::film();
    at_page(&mut app, "Shortcuts");
    app.press("Add a key for play or pause");
    app.picture("settings-key-waits");
    app.key("x");
    assert_eq!(
        kept(&mut app)["keymap"]["changes"]["play"],
        json!(["Space", "X"])
    );
    app.press("X, change the key for play or pause");
    app.press("Remove");
    assert_eq!(kept(&mut app)["keymap"]["changes"], json!({}));
    give(&mut app, "Space, change the key for play or pause", "x");
    app.press("Back to Space for play or pause");
    assert_eq!(kept(&mut app)["keymap"]["changes"], json!({}));
    give(
        &mut app,
        "Space, change the key for play or pause",
        "escape",
    );
    assert_eq!(app.tell(json!({ "do": "windows" })), 2);
    give(&mut app, "Space, change the key for play or pause", "x");
    app.key("escape");
    app.key("space");
    assert_eq!(app.state()["playing"], false);
    app.key("x");
    let state = app.tell(json!({ "do": "state" }));
    assert_eq!(state["playing"], true);
}

#[test]
fn a_key_in_use_asks_what_to_do_and_the_menus_keep_theirs() {
    let mut app = App::film();
    at_page(&mut app, "Shortcuts");
    let play = "Space, change the key for play or pause";
    give(&mut app, play, "cmd+z");
    assert!(app.says("⌘Z stays with the menu"));
    app.press("Cancel");
    give(&mut app, play, "k");
    assert!(app.find("K is the key for pause.").is_some());
    app.picture("settings-key-clash");
    app.press("Swap");
    let changes = kept(&mut app)["keymap"]["changes"].clone();
    assert_eq!(changes, json!({ "play": ["K"], "pause": ["Space"] }));
    give(&mut app, "Add a key for pause", "j");
    app.press("Replace");
    let changes = kept(&mut app)["keymap"]["changes"].clone();
    assert_eq!(changes["pause"], json!(["Space", "J"]));
    assert_eq!(changes["shuttleBack"], json!([]));
    app.press("Reset all");
    app.press("Cancel");
    assert_ne!(kept(&mut app)["keymap"]["changes"], json!({}));
    app.press("Reset all");
    app.press("Use these keys");
    assert_eq!(kept(&mut app)["keymap"]["changes"], json!({}));
}

#[test]
fn keys_and_panels_outlive_the_app() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("data/ui.json");
    let path = file.to_str().unwrap();
    let mut app = App::start(&["--sample", "film", "--preferences", path]);
    app.key("cmd+shift+l");
    app.press("Snapping");
    app.press("Inspector");
    let shot = app.on_lane("V1", 150.0);
    app.click(shot);
    app.press("Speed");
    let before = app.state()["panels"].clone();
    assert_eq!(before["library"], 0.0);
    at_page(&mut app, "Shortcuts");
    give(&mut app, "Space, change the key for play or pause", "x");
    app.until("written", |_| {
        std::fs::read_to_string(&file).is_ok_and(|text| text.contains("\"X\""))
    });
    drop(app);
    let mut app = App::start(&["--sample", "film", "--preferences", path]);
    assert_eq!(app.state()["panels"], before);
    assert_eq!(app.state()["snapping"], false);
    let shot = app.on_lane("V1", 150.0);
    app.click(shot);
    assert!(app.find("Speed").is_some() && app.find("Keep the pitch").is_none());
    at_page(&mut app, "Shortcuts");
    assert!(app.find("X, change the key for play or pause").is_some());
    app.press("General");
    app.press("Reset panel sizes");
    app.key("escape");
    app.until("open", |app| app.state()["panels"]["library"] != 0.0);
}

#[test]
fn a_change_is_written_while_others_follow() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("ui.json");
    let path = file.to_str().unwrap();
    let mut app = App::start(&["--sample", "film", "--preferences", path]);
    at_page(&mut app, "Editing");
    app.press("Snapping");
    app.focus("AXIncrementor", "Photo length");
    let mut keys = ["up", "down"].into_iter().cycle();
    app.until("written", |app| {
        app.key(keys.next().unwrap());
        std::fs::read_to_string(&file).is_ok_and(|text| text.contains("\"snapping\": false"))
    });
    app.kill();
    let mut app = App::start(&["--sample", "film", "--preferences", path]);
    assert_eq!(app.state()["snapping"], false);
}

#[test]
fn a_broken_file_of_preferences_opens_as_a_new_one() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("ui.json");
    std::fs::write(&file, "{ \"snapping\": 3").unwrap();
    let path = file.to_str().unwrap();
    let mut app = App::start(&["--sample", "film", "--preferences", path]);
    assert_eq!(app.state()["snapping"], true);
}

#[test]
fn environments_show_with_their_lab() {
    let mut app = App::film();
    at_page(&mut app, "Labs");
    assert!(
        app.tree()
            .iter()
            .all(|it| it["role"] != "AXRadioButton" || it["name"] != "Environments")
    );
    app.press("Environments");
    app.tell(json!({ "do": "menu", "menu": "Uncut", "item": "Environments…" }));
    assert_eq!(app.state()["page"], "Environments");
    app.picture("settings-environments");
}

#[test]
fn usage_that_goes_nowhere_cannot_be_turned_on() {
    let mut app = App::film();
    at_page(&mut app, "Privacy");
    let name = "Send anonymous usage data";
    app.press(name);
    assert!(!is_on(&mut app, name));
    let help = app.find(name).unwrap()["help"].to_string();
    assert!(help.contains("nowhere to send it"), "{help}");
}

#[test]
fn a_plugin_runs_after_a_yes_to_what_it_asks() {
    let mut app = App::film();
    at_page(&mut app, "Plugins");
    app.press("Get TypeGPU effects");
    let title = "Allow TypeGPU effects?";
    app.until("what it asks", |app| app.find(title).is_some());
    app.picture("settings-plugin-asks");
    assert!(app.says("Runs shaders on the graphics processor."));
    app.press("Not now");
    assert!(app.find(title).is_none());
    assert!(!is_on(&mut app, "TypeGPU effects"));
    app.press("TypeGPU effects");
    app.key("return");
    app.press("Allow");
    app.until("on", |app| is_on(app, "TypeGPU effects"));
    app.press("TypeGPU effects");
    assert!(!is_on(&mut app, "TypeGPU effects"));
    app.press("Remove TypeGPU effects");
    assert!(app.find("Get TypeGPU effects").is_some());
}

#[test]
fn a_key_of_a_service_goes_in_and_never_shows() {
    let mut app = App::film();
    at_page(&mut app, "Agent");
    app.press("Add key for Google");
    app.write("a-made-up-key");
    app.picture("settings-key-typed");
    assert!(
        !app.tree()
            .iter()
            .any(|it| it.to_string().contains("a-made-up-key"))
    );
    app.press("Save");
    assert!(app.find("Replace key for Google").is_some());
    app.press("Remove key for Google");
    assert!(app.find("Add key for Google").is_some());
}

#[test]
fn an_outside_agent_gets_its_setup_with_the_token_hidden() {
    let mut app = App::film();
    at_page(&mut app, "Agent");
    let page = app.place("Agent");
    let page = crate::app::At(page.0 + 300.0, page.1);
    app.scroll(page, -2000);
    assert!(app.find("Copy").is_none());
    app.press("Let agents outside Uncut work on the open project");
    app.scroll(page, -2000);
    assert!(!app.says("sample-token-one"));
    app.press("Show token");
    assert!(app.says("sample-token-one"));
    app.picture("settings-outside");
    assert!(app.says("claude mcp add --scope user uncut -- "));
    app.press("Copy the command for Codex");
    app.press("New token");
    assert!(app.says("sample-token-two"));
}

#[test]
fn a_mac_without_an_agent_says_so_on_the_welcome_screen() {
    let mut app = App::start(&["--setup", "bare"]);
    app.picture("welcome-bare");
    app.press("Install Claude Code or Codex");
    assert_eq!(app.state()["page"], "Agent");
    assert!(app.find("Claude Code, Not on this Mac").is_some());
    app.press("Check again");
    app.until("found", |app| {
        app.find("Claude Code, Not on this Mac").is_some()
    });
    drop(app);
    let mut app = App::start(&["--setup", "signed-out"]);
    assert!(app.find("Sign in to Claude Code").is_some());
    drop(app);
    assert!(
        App::start(&["--sample", "welcome"])
            .find("Claude Code is ready")
            .is_some()
    );
}

#[test]
fn the_project_menu_shows_the_settings_of_the_project() {
    let mut app = App::film();
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    app.key("cmd+alt+1");
    app.press("Project");
    app.press("Project settings");
    assert!(app.selected().is_empty());
    assert_eq!(app.state()["view"], "Edit");
    assert!(app.find("Frame rate, 30 fps").is_some());
}

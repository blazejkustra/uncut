//! The menu bar: what is in it, and that it goes to the focused field first.

use std::process::Command;

use serde_json::{Value, json};

use crate::app::App;
use crate::real::Place;
use crate::studio::{Studio, helper, ready, say, until};

fn item(menus: &Value, menu: &str, name: &str) -> Value {
    let menus = menus.as_array().unwrap();
    let menu = menus.iter().find(|it| it["name"] == menu).unwrap();
    let items = menu["items"].as_array().unwrap();
    let starts = |it: &&Value| it["name"].as_str().is_some_and(|it| it.starts_with(name));
    items
        .iter()
        .find(starts)
        .unwrap_or_else(|| panic!("no {name}"))
        .clone()
}

fn choose(app: &mut App, menu: &str, item: &str) {
    app.tell(json!({ "do": "menu", "menu": menu, "item": item }));
}

#[test]
fn entries_follow_what_is_on_screen() {
    let mut app = App::start(&["--sample", "welcome"]);
    app.wait();
    let menus = app.tell(json!({ "do": "menus" }));
    for name in [
        "About",
        "Check for Updates",
        "Settings",
        "Agents and Setup",
        "Services",
        "Hide Uncut",
        "Hide Others",
        "Show All",
        "Quit",
    ] {
        item(&menus, "Uncut", name);
    }
    for name in [
        "Set Up Uncut",
        "Keyboard Shortcuts",
        "Uncut on GitHub",
        "Send Feedback",
        "Report an Issue",
        "Privacy",
        "Licence",
        "Third-Party Notices",
    ] {
        assert_eq!(item(&menus, "Help", name)["on"], true, "{name}");
    }
    assert_eq!(item(&menus, "Uncut", "Check for Updates…")["on"], true);
    assert_eq!(item(&menus, "File", "Export")["on"], false);
    assert_eq!(item(&menus, "File", "Close Window")["on"], true);
    let recents = item(&menus, "File", "Open Recent");
    assert_eq!(recents["items"].as_array().unwrap().len(), 5);
    choose(&mut app, "File", "Night harbour");
    assert_eq!(app.state()["project"]["name"], "Night harbour");
    let menus = app.tell(json!({ "do": "menus" }));
    assert_eq!(item(&menus, "File", "Export")["on"], true);
    assert_eq!(item(&menus, "File", "Import from Link")["on"], true);
    assert_eq!(item(&menus, "File", "Import…")["on"], true);
    assert_eq!(item(&menus, "View", "Zoom In")["on"], true);
    choose(&mut app, "File", "Close Project");
    assert!(app.state()["project"].is_null());
}

#[test]
fn a_build_that_gets_no_updates_says_why_and_cannot_ask() {
    let place = Place::new();
    let mut app = place.open();
    let menus = app.tell(json!({ "do": "menus" }));
    let check = item(&menus, "Uncut", "Check for Updates");
    assert_eq!(check["on"], false);
    assert_eq!(
        check["name"],
        "Check for Updates (Only in released versions)"
    );
}

#[test]
fn a_new_window_has_its_own_project() {
    let mut app = App::film();
    app.key("shift+cmd+n");
    app.wait();
    assert_eq!(app.tell(json!({ "do": "windows" })), 2);
    choose(&mut app, "File", "Close Window");
    app.until("closed", |app| app.tell(json!({ "do": "windows" })) == 1);
    assert_eq!(app.state()["project"]["name"], "Croatia, day four");
}

#[test]
fn select_all_and_undo_go_to_the_field_that_is_typed_in() {
    let mut app = App::film();
    choose(&mut app, "Edit", "Select All");
    assert_eq!(app.selected().len(), 17);
    app.key("escape");
    app.press("Find");
    app.write("sun");
    choose(&mut app, "Edit", "Select All");
    app.write("road");
    assert!(app.selected().is_empty());
    assert!(app.find("The coast road, 0:46").is_some());
    assert!(app.find("Morning talk, 4:08").is_none());
}

#[test]
fn the_view_menu_says_what_shows_and_changes_it() {
    let mut app = App::film();
    let on = |app: &mut App, panel: &str| app.state()["panels"][panel].as_f64() > Some(0.0);
    for (name, panel) in [("Inspector", "inspector"), ("Timeline", "timeline")] {
        let before = on(&mut app, panel);
        choose(&mut app, "View", name);
        assert_eq!(on(&mut app, panel), !before, "{name}");
    }
    choose(&mut app, "View", "Chat View");
    assert_eq!(app.state()["view"], "Chat");
    choose(&mut app, "View", "Edit View");
    assert_eq!(app.state()["view"], "Edit");
    choose(&mut app, "View", "Picture on the Whole Screen");
    assert_eq!(app.state()["full"], true);
    app.key("escape");
    assert_eq!(app.state()["full"], false);

    choose(&mut app, "File", "Close Project");
    let menus = app.tell(json!({ "do": "menus" }));
    assert_eq!(item(&menus, "View", "Inspector")["on"], false);
    assert_eq!(item(&menus, "Edit", "Split at the Playhead")["on"], false);
    assert_eq!(item(&menus, "View", "Full Screen")["on"], true);
}

/// What an entry does that macOS adds to the menu bar.
fn perform(app: &mut App, action: &str) {
    let done = app.tell(json!({ "do": "perform", "action": action }));
    assert_eq!(done, true, "{action}");
}

#[test]
fn windows_become_tabs_and_part_again() {
    let mut app = App::film();
    app.key("shift+cmd+n");
    let count = |app: &mut App| app.tell(json!({ "do": "windows" }));
    app.until("a second window", |app| count(app) == 2);
    app.wait();
    assert!(!app.says("Close Croatia, day four"));
    let menu = app.tell(json!({ "do": "windowMenu" }));
    let menu = menu.as_array().unwrap();
    for name in ["Croatia, day four", "Uncut", "Minimise"] {
        let times = menu.iter().filter(|it| *it == name).count();
        assert_eq!(times, 1, "{name} in {menu:?}");
    }

    perform(&mut app, "mergeAllWindows:");
    app.until("the tabs", |app| app.says("Close Croatia, day four"));
    app.picture("window-tabs");
    perform(&mut app, "moveTabToNewWindow:");
    app.until("no tabs", |app| !app.says("Close Croatia, day four"));

    perform(&mut app, "mergeAllWindows:");
    app.until("the tabs again", |app| app.says("Close Croatia, day four"));
    app.press("Close Croatia, day four");
    app.until("one window", |app| count(app) == 1);
    app.until("no strip", |app| !app.says("Close Uncut"));
}

/// The programs that were started with this path.
fn runs(path: &str) -> bool {
    let all = Command::new("ps")
        .args(["-A", "-ww", "-o", "command="])
        .output();
    String::from_utf8_lossy(&all.unwrap().stdout).contains(path)
}

#[test]
fn a_closed_tab_asks_and_ends_the_work_of_its_project() {
    let studio = Studio::new(&json!([[{ "sleep": 60_000 }]]));
    let claude = helper("fake-claude.ts");
    let claude = studio.program("claude", &format!("{claude} \"$@\"; exit $?"));
    let studio = studio.with("UNCUT_CLAUDE", &claude);
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Take your time");
    until(&mut app, "its work", |state| {
        state["chat"]["status"] != "Idle"
    });
    app.until("its program", |_| runs(&claude));

    app.key("shift+cmd+n");
    app.until("a second window", |app| {
        app.tell(json!({ "do": "windows" })) == 2
    });
    perform(&mut app, "mergeAllWindows:");
    app.until("the tabs", |app| app.says("Close Film"));
    app.picture("tab-works");
    let is_film = |app: &mut App| app.state()["project"]["name"] == "Film";
    let is_harbour = |app: &mut App| app.state()["project"]["name"] == "Harbour";
    let was_film = is_film(&mut app);
    app.key("ctrl+tab");
    app.until("the other tab", |app| is_film(app) != was_film);

    if was_film {
        app.key("ctrl+tab");
        app.until("the film", is_film);
    }
    app.press("Project");
    app.press("Rename");
    app.write("Harbour");
    app.key("return");
    app.until("the new name", |app| app.says("Close Harbour"));
    app.key("ctrl+tab");
    app.until("the other tab again", |app| !is_harbour(app));
    app.picture("tab-renamed");

    app.press("Close Harbour");
    app.until("the question", |app| app.says("Close this project?"));
    app.picture("tab-asks");
    app.press("Stop and close");
    app.until("one window", |app| {
        app.tell(json!({ "do": "windows" })) == 1
    });
    app.until("no program", |_| !runs(&claude));
}

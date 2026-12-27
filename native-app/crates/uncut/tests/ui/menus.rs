//! The menu bar: what is in it, and that it goes to the focused field first.

use serde_json::{Value, json};

use crate::app::App;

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
    assert_eq!(item(&menus, "Uncut", "Check for Updates")["on"], false);
    assert_eq!(item(&menus, "File", "Export")["on"], false);
    assert_eq!(item(&menus, "File", "Close Window")["on"], true);
    let recents = item(&menus, "File", "Open Recent");
    assert_eq!(recents["items"].as_array().unwrap().len(), 5);
    choose(&mut app, "File", "Night harbour");
    assert_eq!(app.state()["project"]["name"], "Night harbour");
    let menus = app.tell(json!({ "do": "menus" }));
    assert_eq!(item(&menus, "File", "Export")["on"], true);
    assert_eq!(item(&menus, "File", "Import from Link")["on"], true);
    choose(&mut app, "File", "Close Project");
    assert!(app.state()["project"].is_null());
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

#[test]
fn the_window_menu_lists_the_windows_by_their_projects() {
    let mut app = App::film();
    app.key("shift+cmd+n");
    app.until("open", |app| app.tell(json!({ "do": "windows" })) == 2);
    let menus = app.tell(json!({ "do": "menus" }));
    for name in [
        "Minimise",
        "Zoom",
        "Bring All to Front",
        "Croatia, day four",
    ] {
        assert_eq!(item(&menus, "Window", name)["on"], true, "{name}");
    }
}

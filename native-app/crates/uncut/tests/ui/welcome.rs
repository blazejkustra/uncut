//! The welcome screen and the form of a new project.

use crate::app::App;

#[test]
fn a_recent_project_opens_and_closing_comes_back() {
    let mut app = App::start(&["--sample", "welcome"]);
    for name in ["New project", "Open", "Continue"] {
        assert!(app.find(name).is_some(), "{name}");
    }
    app.press("Continue");
    let state = app.state();
    assert_eq!(state["project"]["name"], "Croatia, day four");
    assert!(state["window"][0].as_f64().unwrap() >= 960.0);
    app.key("cmd+w");
    app.press("Road trip teaser, Yesterday");
    assert_eq!(app.state()["project"]["name"], "Road trip teaser");
}

#[test]
fn a_new_project_takes_its_shape_name_and_rate_from_the_form() {
    let mut app = App::start(&["--sample", "welcome"]);
    app.key("cmd+n");
    assert_eq!(app.state()["sheet"], true);
    app.picture("new-project");
    app.write("Harbour at night");
    app.press("Vertical, 1080 × 1920, 30 fps");
    app.press("Create project");
    let state = app.state();
    assert_eq!(state["project"]["name"], "Harbour at night");
    assert_eq!(state["sheet"], false);
    assert!(
        app.find("Fit the project").is_none(),
        "there is nothing to edit yet"
    );
    app.write("Cut it to the beat");
    app.picture("empty-project");
    let field = app.find_role("AXTextArea", "Message to the agent");
    assert_eq!(field["value"], "Cut it to the beat");
    app.press("Edit by hand");
    assert!(app.find("Edit by hand").is_none() && app.find("Fit the project").is_some());
    let field = app.find_role("AXTextArea", "Message to the agent");
    assert_eq!(field["value"], "Cut it to the beat", "the words are lost");
}

#[test]
fn a_name_that_exists_is_refused_with_a_reason() {
    let mut app = App::start(&["--sample", "welcome"]);
    app.key("cmd+n");
    app.write("Drone tests");
    app.press("Create project");
    let state = app.state();
    assert!(state["project"].is_null());
    let tree = app.tree();
    let says = |node: &serde_json::Value| {
        let text = |field: &str| node[field].as_str().unwrap_or_default().to_string();
        (text("name") + &text("value") + &text("help")).contains("already a project")
    };
    assert!(tree.iter().any(says));
}

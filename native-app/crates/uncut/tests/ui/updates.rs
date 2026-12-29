//! A newer version of the app: found, offered quietly, and installed with a restart.

use serde_json::json;

use crate::app::App;

#[test]
fn a_new_version_is_offered_and_restarts_the_app() {
    let mut app = App::start(&[
        "--sample", "film", "--update", "0.4.2", "--size", "1440x900",
    ]);
    app.tell(json!({ "do": "menu", "menu": "Uncut", "item": "Check for Updates…" }));
    app.until("the notice", |app| app.says("Uncut 0.4.2 is ready"));
    app.picture("update-ready");
    app.press("Later");
    assert!(!app.says("Uncut 0.4.2 is ready"));
    app.key("cmd+,");
    app.picture("update-settings");
    assert!(app.press_and_quit("Restart to update"));
}

#[test]
fn the_newest_version_says_so() {
    let mut app = App::start(&["--sample", "film", "--size", "1440x900"]);
    app.tell(json!({ "do": "menu", "menu": "Uncut", "item": "Check for Updates…" }));
    app.until("the news", |app| app.says_now("is the newest version"));
    app.picture_now("update-none");
}

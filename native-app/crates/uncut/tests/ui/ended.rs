//! Graphics that only older versions of Uncut drew: what is said of them, and what can be done.

use std::fs;

use serde_json::json;

use crate::app::App;
use crate::real::Place;

const SAID: &str = "1 graphic from an older version of Uncut can't be drawn, 0:01 to 0:02.";

/// A film of three seconds with such a graphic in its second one, and a folder for its video.
fn film(place: &Place) -> App {
    assert!(place.with_clip(3).quit());
    let mut project = place.saved();
    let tracks = project["tracks"].as_array_mut().unwrap();
    tracks.insert(
        0,
        json!({ "id": "over", "kind": "video", "name": "Over", "items": [
            { "id": "old", "type": "graphic", "src": "graphics/panel.html", "start": 30, "duration": 30 },
        ] }),
    );
    fs::write(place.film().join("graphics/panel.html"), "<p>Hello</p>").unwrap();
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();
    let folder = place.path().join("Movies");
    fs::create_dir(&folder).unwrap();
    let preferences = json!({ "exportFolder": folder }).to_string();
    fs::write(place.data().join("ui.json"), preferences).unwrap();
    place.open()
}

#[test]
fn an_export_says_which_graphics_it_lacks_and_shows_them() {
    let place = Place::new();
    let mut app = film(&place);
    app.press("Export");
    app.until("said", |app| app.says(SAID));
    app.picture("ended-sheet");
    app.key("cmd+return");
    app.until("exported", |app| {
        app.state()["exports"][0]["phase"] == "done"
    });
    app.picture("ended-exported");
    assert_eq!(app.state()["exports"][0]["warnings"], json!([SAID]));
    app.press("Show the graphic at 0:01");
    app.until("there", |app| app.selected() == ["old"]);
    assert_eq!(app.number("frame"), 30.0);
    app.until("offered", |app| app.says("Ask the agent to remake it"));
    app.picture("ended-viewer");
    app.press("Ask the agent to remake it");
    app.until("written", |app| {
        let message = app.find("Message to the agent");
        let words = message.and_then(|it| it["value"].as_str().map(str::to_string));
        words.is_some_and(|words| words.starts_with("Make the graphic at 0:01 to 0:02 again."))
    });
    app.picture("ended-message");
    app.press("Remove");
    app.until("gone", |app| {
        app.clip("old").is_none() && !app.says("Ask the agent to remake it")
    });
}

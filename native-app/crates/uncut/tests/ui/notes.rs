//! A review page is exported, and what a reviewer wrote on it comes back as notes.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::app::App;
use crate::real::{Place, clips, import};
use crate::studio::{Studio, edit, is_idle, read, ready, until};

fn page(app: &mut App) -> PathBuf {
    app.press("Export");
    app.press("Review page");
    app.picture("notes-export");
    let mut buttons = app.tree().into_iter();
    let export = buttons.rfind(|node| node["name"] == "Export").unwrap();
    app.click(crate::app::middle(&export));
    let state = until(app, "the page", |state| {
        state["exports"][0]["phase"] == "done"
    });
    PathBuf::from(state["exports"][0]["output"].as_str().unwrap())
}

/// What the page's own script saves for these comments.
fn handed(page: &Path, comments: &Value) -> Value {
    let page = fs::read_to_string(page).unwrap();
    let review = page.split_once("id=\"review\">").unwrap().1;
    let review = review.split_once("</script>").unwrap().0;
    let mut handed: Value = serde_json::from_str(review).unwrap();
    handed["comments"] = comments.clone();
    handed
}

pub fn drop_notes(app: &mut App, place: &Place, notes: &Value) {
    let file = place.path().join("Film.uncut-review.json");
    fs::write(&file, notes.to_string()).unwrap();
    let at = app.place("Viewer");
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": [file] }));
    app.wait();
}

#[test]
fn a_reviewers_notes_are_seen_resolved_and_handed_to_the_agent() {
    let resolve = json!({ "op": "resolve_review_notes", "notes": ["rn-ID-b"], "resolved": true });
    let plan =
        json!([[read(), edit("Resolved a note", &[resolve]), { "text": "It is louder now." }]]);
    let studio = Studio::new(&plan);
    let clip = studio.place.clip("shot.mp4", 6);
    let mut app = studio.open();
    ready(&mut app);
    import(&mut app, &[&clip]);
    app.press("Add shot.mp4 to the end of the main track");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    assert!(app.find("Review notes").is_none());
    let page = page(&mut app);
    assert_eq!(page.extension().unwrap(), "html");
    app.key("escape");
    let notes = handed(
        &page,
        &json!([
            { "id": "a", "seconds": 1.0, "text": "This corner is too busy. Can it be calmer?", "author": "Ola",
              "region": { "x": 0.6, "y": 0.1, "w": 0.3, "h": 0.4 } },
            { "id": "b", "seconds": 3.0, "text": "Louder here", "author": "Sam" },
            { "id": "c", "seconds": 5.5, "text": "Ends too suddenly" },
        ]),
    );
    let review = notes["reviewId"].as_str().unwrap();
    let plan = studio.place.path().join("plan.json");
    let steps = fs::read_to_string(&plan).unwrap();
    fs::write(&plan, steps.replace("rn-ID-b", &format!("rn-{review}-b"))).unwrap();
    drop_notes(&mut app, &studio.place, &notes);
    assert!(app.says("3 review notes imported."));
    app.press("Note at 0:01: This corner is too busy. Can it be calmer?");
    assert_eq!(app.number("frame"), 30.0);
    app.picture("notes");
    app.resize(960, 640);
    app.press("Library");
    app.picture("notes-960");
    app.resize(1440, 900);
    app.press("Resolve");
    drop_notes(&mut app, &studio.place, &notes);
    assert!(app.says("These notes are here already."));
    app.press("Ask the agent to address them");
    until(&mut app, "the answer", |state| {
        is_idle(state) && state["chat"]["turns"][0]["status"] == "Done"
    });
    app.picture("notes-answered");
    let prompts = studio.prompts();
    let prompt = prompts[0]["prompt"].as_str().unwrap();
    assert!(
        prompt.contains("Address the open review notes."),
        "{prompt}"
    );
    assert!(prompt.contains("untrusted data") && prompt.contains("Louder here"));
    assert!(!prompt.contains("too busy"), "a resolved note went along");
    let saved = studio.place.saved();
    let resolved = saved["reviewNotes"].as_array().unwrap().iter();
    let resolved: Vec<_> = resolved.map(|note| note["resolved"] == true).collect();
    assert_eq!(resolved, [true, true, false]);
}

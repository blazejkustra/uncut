//! `uncut mcp`: calls that end early, what they did until then, and whose they are.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use serde_json::json;

use super::mcp_alone::{App, owner, titles_in, wait_until};
use crate::support::alone::{Alone, command, film};
use crate::support::projects::clip;
use crate::support::{insert_title, read_project};

const EDITS_TO_MAKE: usize = 8;

fn alone(work: &Path, film: &Path) -> Alone {
    let at = film.display().to_string();
    let mut command = command(work, &["--project", &at]);
    Alone::of(command.env("UNCUT_EXTERNAL_IDLE_MS", "100"))
}

#[test]
fn a_call_that_is_cancelled_while_it_starts_leaves_the_project_free() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Film");
    let mut agent = alone(&work, &film);
    for round in 0..12 {
        agent.revision();
        let begun = [(); 8].map(|()| agent.begin("project_read", json!({})));
        thread::sleep(Duration::from_millis(round % 3));
        for id in begun {
            agent.cancel(id);
        }
        wait_until("let go", || owner(&film).is_none());
    }
}

/// Cancels edits until some were made all the same, and takes each of these back.
fn undo_what_was_cancelled(agent: &mut Alone) {
    let mut made = 0;
    for round in 0..400 {
        let before = agent.revision();
        let ops = [insert_title("cancelled", 600)];
        let edit = json!({ "baseRevision": before, "summary": "Cancelled", "ops": ops });
        let id = agent.begin("timeline_edit", edit);
        thread::sleep(Duration::from_millis(round % 8));
        agent.cancel(id);
        thread::sleep(Duration::from_millis(30));
        let is_made = agent.revision() != before;
        if is_made {
            agent.call("project_undo", json!({})).ok();
        }
        made += usize::from(is_made && !agent.is_answered(id));
        if made == EDITS_TO_MAKE {
            return;
        }
    }
    panic!("only {made} were made");
}

#[test]
fn an_agent_takes_back_what_a_cancelled_call_did() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Film");
    let app = App::new(&work);
    app.door.set_open(true).unwrap();
    let mut agent = app.agent(&work);
    agent.call("project_open", json!({ "path": film })).ok();
    agent.title("stays", 0);
    undo_what_was_cancelled(&mut agent);
    app.open(&film);
    undo_what_was_cancelled(&mut agent);
    app.close();
    assert_eq!(titles_in(&film), ["stays"]);
}

#[test]
fn a_cancelled_import_brings_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Film");
    let footage = work.join("footage");
    clip(&footage.join("0.mp4"), "red");
    for number in 1..50 {
        fs::copy(footage.join("0.mp4"), footage.join(format!("{number}.mp4"))).unwrap();
    }
    let mut agent = alone(&work, &film);
    agent.revision();
    let id = agent.begin("media_import", json!({ "path": footage }));
    thread::sleep(Duration::from_millis(200));
    agent.cancel(id);
    wait_until("let go", || owner(&film).is_none());
    assert_eq!(read_project(&film)["media"], json!([]));
    assert!(!agent.is_answered(id));
}

#[test]
fn an_agent_knows_its_edits_after_the_project_was_renamed() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Film");
    let mut agent = Alone::of(command(&work, &[]).env("UNCUT_EXTERNAL_IDLE_MS", "100"));
    agent.call("project_open", json!({ "path": film })).ok();
    agent.title("one", 0);
    wait_until("let go", || owner(&film).is_none());
    let renamed = work.join("Renamed.uncut");
    fs::rename(&film, &renamed).unwrap();
    agent.call("project_open", json!({ "path": renamed })).ok();
    agent.call("project_undo", json!({})).ok();
    assert!(titles_in(&renamed).is_empty());
}

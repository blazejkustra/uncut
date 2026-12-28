//! `uncut mcp`: Claude Code and Codex use Uncut's tools with the app closed.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use crate::support::alone::{Alone, command, film};
use crate::support::{read_project, titles};

const SOON: Duration = Duration::from_secs(5);

fn titles_in(film: &Path) -> Vec<String> {
    titles(&json!({ "project": read_project(film) }))
}

fn probed(file: &str) -> Value {
    let probed = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-of",
            "json",
            "-show_streams",
            "-show_format",
        ])
        .arg(file)
        .output()
        .unwrap();
    serde_json::from_slice(&probed.stdout).unwrap()
}

#[test]
fn a_film_is_opened_edited_undone_and_exported_without_the_app() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "My film");
    let mut agent = Alone::start(&work, &[]);
    let hello = agent.ask("initialize", json!({ "protocolVersion": "2025-06-18" }));
    assert_eq!(hello["result"]["serverInfo"]["name"], "uncut");
    agent.write(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    let listed = agent.ask("tools/list", json!({}))["result"]["tools"].take();
    let names: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|it| &it["name"])
        .collect();
    for tool in [
        "project_open",
        "timeline_edit",
        "project_undo",
        "project_redo",
        "export_video",
    ] {
        assert!(names.contains(&&json!(tool)), "{tool}");
    }

    let nowhere = work.join("Nowhere.uncut");
    agent
        .call("project_read", json!({}))
        .refused(&["project_open"]);
    agent
        .call("project_open", json!({ "path": nowhere }))
        .refused(&["Nowhere.uncut"]);
    agent.call("project_open", json!({ "path": film })).ok();
    agent.title("one", 0);
    agent.title("two", 30);
    assert_eq!(titles_in(&film), ["one", "two"]);

    let undone = agent.call("project_undo", json!({})).ok();
    assert!(undone.text.contains("Title two"), "{}", undone.text);
    assert_eq!(titles_in(&film), ["one"]);
    agent.call("project_undo", json!({})).ok();
    assert!(titles_in(&film).is_empty());
    agent.call("project_undo", json!({})).refused(&["nothing"]);
    agent.call("project_redo", json!({})).ok();
    let redone = agent.call("project_redo", json!({})).ok().json();
    assert_eq!(titles_in(&film), ["one", "two"]);
    agent.call("project_redo", json!({})).refused(&["nothing"]);
    let three = crate::support::insert_title("three", 60);
    agent
        .edit(&redone["revision"], &[three], "Title three")
        .ok();
    assert_eq!(titles_in(&film), ["one", "two", "three"]);

    let movies = work.join("home/Movies");
    let export = json!({ "preset": "draft", "loudness": "off", "folder": movies });
    agent
        .call("export_video", export.clone())
        .refused(&["--allow export", "without a window"]);
    assert_eq!(fs::read_dir(&movies).unwrap().count(), 0);
    agent.hang_up();
    agent.end(SOON);

    let at = film.display().to_string();
    let mut agent = Alone::start(&work, &["--project", &at, "--allow", "export"]);
    let saved = agent.call("export_video", export).ok().json();
    let probed = probed(saved["saved"].as_str().unwrap());
    let seconds: f64 = probed["format"]["duration"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((seconds - 3.0).abs() < 0.1, "{probed}");
    assert_eq!(probed["streams"][0]["codec_type"], "video", "{probed}");
    let other = self::film(&work, "Other");
    agent
        .call("project_open", json!({ "path": other }))
        .refused(&["--project"]);
    agent.call("project_open", json!({ "path": film })).ok();
}

#[test]
fn a_kind_of_card_that_is_not_there_ends_the_start() {
    let folder = tempfile::tempdir().unwrap();
    let output = command(folder.path(), &["--allow", "export,everything"])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{errors}");
    assert!(output.stdout.is_empty());
    for word in ["everything", "export", "generate", "edit"] {
        assert!(errors.contains(word), "{errors}");
    }
}

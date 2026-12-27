//! Timelines that go to other editors, and come back.

mod support;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use support::projects::{clip, media_of, project};
use support::talk::{Talk, call};
use support::{Connection, Server, read_project};

struct Stage {
    server: Server,
    client: Connection,
}

impl Stage {
    fn new() -> Self {
        let server = Server::start();
        let client = server.connect();
        Self { server, client }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.server.work().join(name)
    }

    fn project(&mut self, name: &str) -> PathBuf {
        project(&self.server, &mut self.client, name, &[])
    }

    fn import(&mut self, paths: &[PathBuf]) -> Value {
        let jobs = self.client.request("media.jobs", json!({}));
        let started = self.client.ok("media.import", json!({ "paths": paths }));
        let is_over = |jobs: &Value| {
            let mut jobs = jobs.as_array().unwrap().iter();
            jobs.any(|job| job["id"] == started["jobId"] && job["phase"] == "done")
        };
        let jobs = self.client.event_where(jobs, is_over);
        jobs.as_array().unwrap().last().unwrap()["result"].clone()
    }

    fn edit(&mut self, ops: Value) {
        self.client.ok("project.edit", json!({ "ops": ops }));
    }

    fn refusal(&mut self, asked: Value) -> String {
        let error = self.client.error("export.timeline", asked);
        error["reason"].as_str().unwrap().to_owned()
    }

    fn save(&mut self, name: &str) -> (String, Value) {
        let output = self.at(name);
        let saved = self
            .client
            .ok("export.timeline", json!({ "output": output }));
        let text = fs::read_to_string(output).unwrap();
        (text, saved["warnings"].clone())
    }
}

/// Two assets of half a second at 25 frames a second, each played whole on the main track.
fn timeline_of(first: &Path, second: &Path) -> String {
    let source = |path: &Path| format!("file://{}", path.display());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE fcpxml>
<fcpxml version="1.9"><resources>
<format id="r1" frameDuration="100/2500s" width="1280" height="720"/>
<asset id="a1" name="First" start="0s" hasVideo="1"><media-rep kind="original-media" src="{}"/></asset>
<asset id="a2" name="Second" start="0s" hasVideo="1"><media-rep kind="original-media" src="{}"/></asset>
</resources><library><event><project name="Cut"><sequence format="r1"><spine>
<asset-clip ref="a1" name="First" offset="0s" duration="10/25s"/>
<asset-clip ref="a2" name="Second" offset="10/25s" duration="10/25s"/>
</spine></sequence></project></event></library></fcpxml>"#,
        source(first),
        source(second),
    )
}

fn items(project: &Path) -> Vec<Value> {
    let tracks = read_project(project)["tracks"].take();
    let tracks = tracks.as_array().unwrap().iter();
    let items = tracks.flat_map(|track| track["items"].as_array().unwrap().clone());
    items.collect()
}

#[test]
fn a_timeline_that_went_out_comes_back_with_its_media() {
    let mut stage = Stage::new();
    stage.project("Before");
    let (blue, red) = (stage.at("blue.mp4"), stage.at("red one.mp4"));
    clip(&blue, "blue");
    clip(&red, "red");
    let imported = stage.import(&[blue, red]);
    let id = |at: usize| imported["imported"][at]["id"].clone();
    let main = read_project(&stage.at("Before.uncut"));
    let mut tracks = main["tracks"].as_array().unwrap().iter();
    let main = tracks.find(|track| track["role"] == "main").unwrap()["id"].clone();
    stage.edit(json!([
        { "op": "insert_item", "track": main,
          "item": { "id": "a", "type": "clip", "media": id(0), "in": 2, "duration": 9 } },
        { "op": "insert_item", "track": main,
          "item": { "id": "b", "type": "clip", "media": id(1), "in": 3, "duration": 8, "gap": 4 } },
        { "op": "insert_item", "track": "text", "item": {
            "id": "t", "type": "text", "start": 5, "duration": 9, "text": "Hello & bye",
            "style": { "preset": "text.title" } } },
    ]));
    let (first, _) = stage.save("cut.fcpxml");

    let after = stage.project("After");
    let cut = stage.at("cut.fcpxml");
    let result = stage.import(std::slice::from_ref(&cut));
    assert_eq!(result["failed"], json!([]));
    assert_eq!(media_of(&after).len(), 2);
    let texts = items(&after);
    let texts: Vec<_> = texts
        .iter()
        .filter_map(|item| item["text"].as_str())
        .collect();
    assert_eq!(texts, ["Hello & bye"]);
    let (again, _) = stage.save("again.fcpxml");
    let above_the_empty_text_track = first.replace(r#"lane="1""#, r#"lane="2""#);
    assert_eq!(again.replace("After", "Before"), above_the_empty_text_track);

    stage.client.ok("project.undo", json!({}));
    assert!(items(&after).is_empty() && media_of(&after).is_empty());
}

#[test]
fn a_timeline_changes_nothing_in_a_project_that_has_one() {
    let mut stage = Stage::new();
    let film = stage.project("Film");
    let blue = stage.at("blue.mp4");
    clip(&blue, "blue");
    stage.edit(json!([support::insert_title("title", 0)]));
    let before = read_project(&film);
    let cut = stage.at("cut.fcpxml");
    fs::write(&cut, timeline_of(&blue, &blue)).unwrap();
    let result = stage.import(std::slice::from_ref(&cut));
    assert_eq!(
        result["failed"],
        json!([{
            "path": cut,
            "message": "A timeline file goes in an empty project: start a new project and import it there.",
        }])
    );
    assert_eq!(read_project(&film), before);
}

#[test]
fn a_file_that_is_gone_keeps_its_place_and_no_other_file_is_taken() {
    let mut stage = Stage::new();
    let film = stage.project("Film");
    let (blue, gone) = (stage.at("blue.mp4"), stage.at("gone.mov"));
    clip(&blue, "blue");
    let cut = stage.at("cut.fcpxml");
    fs::write(&cut, timeline_of(&blue, &gone)).unwrap();
    let result = stage.import(std::slice::from_ref(&cut));
    assert_eq!(result["failed"].as_array().unwrap().len(), 1, "{result}");
    assert_eq!(result["failed"][0]["path"], json!(gone));
    let project = read_project(&film);
    assert_eq!(project["canvas"]["fps"], 25);
    assert_eq!(project["canvas"]["width"], 1280);
    assert_eq!(project["media"][1]["path"], json!(gone));
    assert_eq!(items(&film).len(), 2);

    let other = stage.project("Other");
    let secret = stage.at("secret.txt");
    fs::write(&secret, "mine").unwrap();
    fs::write(&cut, timeline_of(&secret, &blue)).unwrap();
    let result = stage.import(std::slice::from_ref(&cut));
    assert_eq!(result["failed"][0]["path"], json!(secret));
    assert_eq!(media_of(&other).len(), 1);
    assert_eq!(items(&other).len(), 1);
}

#[test]
fn a_timeline_file_replaces_nothing_that_is_needed() {
    let mut stage = Stage::new();
    stage.project("Film");
    let there = stage.server.work().join("there.edl");
    fs::write(&there, "mine").unwrap();
    assert_eq!(stage.refusal(json!({ "output": there })), "empty");
    let title = json!({ "ops": [support::insert_title("title", 0)] });
    stage.client.ok("project.edit", title);
    assert_eq!(stage.refusal(json!({ "output": there })), "exists");
    assert_eq!(
        stage.refusal(json!({ "output": "there.edl" })),
        "invalid-path"
    );
    assert_eq!(
        stage.refusal(json!({ "output": there.with_extension("mp4") })),
        "invalid-path"
    );
    assert_eq!(fs::read_to_string(&there).unwrap(), "mine");
    let asked = json!({ "output": there, "overwrite": true });
    let saved = stage.client.ok("export.timeline", asked);
    assert!(!saved["warnings"].as_array().unwrap().is_empty());
    assert!(fs::read_to_string(&there).unwrap().starts_with("TITLE: "));
}

#[test]
fn a_timeline_an_agent_imports_opens_nothing_outside_its_folder() {
    let bring = call(
        "media_import",
        json!({ "path": "<scratch>/Cuts/cut.fcpxml" }),
    );
    let mut talk = Talk::new(&json!([[bring]]), &[]);
    let cuts = talk.server.work().join("Cuts");
    let (near, link) = (cuts.join("near.mp4"), cuts.join("link.mp4"));
    let far = talk.server.work().join("Private/far.mp4");
    clip(&near, "blue");
    clip(&far, "red");
    symlink(&far, &link).unwrap();
    fs::write(cuts.join("cut.fcpxml"), timeline_of(&link, &near)).unwrap();
    let asked = json!({ "prompt": "Bring the cut in", "access": "auto" });
    talk.turn(&asked, false);
    let answer = &talk.answers()[0];
    assert!(
        answer.text.contains("timeline's own folder"),
        "{}",
        answer.text
    );
    assert!(
        answer.text.contains(r#""timeline":{"path""#),
        "{}",
        answer.text
    );
    let media = media_of(&talk.film);
    assert_eq!(media.len(), 1, "{media:?}");
    assert_eq!(media[0]["path"], json!(near));
    assert_eq!(items(&talk.film).len(), 1);
}

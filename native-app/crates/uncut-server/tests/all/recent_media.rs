//! The media of other projects over the connection, and how they come into the open one.

use std::fs;
use std::path::{Path, PathBuf};

use crate::support::projects::{add, clip, media_of, project, video};
use crate::support::{Connection, Server, authorised, http};
use serde_json::{Value, json};

/// "Test argent" has a take of a phone in its own folder, footage from elsewhere and a sound of the
/// library. "Second" is empty and open.
struct Bench {
    server: Server,
    client: Connection,
    first: PathBuf,
    second: PathBuf,
}

impl Bench {
    fn new() -> Self {
        let server = Server::start();
        let mut client = server.connect();
        let first = project(&server, &mut client, "Test argent", &[]);
        let drone = server.work().join("drone.mp4");
        clip(&first.join("media/captures/take.mp4"), "red");
        clip(&drone, "blue");
        let mut take = video("take", Path::new("media/captures/take.mp4"));
        take["source"] = json!({
            "module": "capture.argent",
            "device": "SIM-IPHONE-16",
            "recordedAt": "2026-10-14T10:00:00.000Z",
        });
        let mut footage = video("drone", &drone);
        footage["source"] = json!({ "module": "import.file", "at": "2026-10-13T10:00:00.000Z" });
        let mut effect = video("boom", &drone);
        effect["source"] = json!({ "module": "library.bundled" });
        add(&mut client, &[take, footage, effect]);
        let second = project(&server, &mut client, "Second", &[]);
        Self {
            server,
            client,
            first,
            second,
        }
    }

    fn found(&mut self, asked: Value) -> Vec<Value> {
        let found = self.client.ok("media.recent", asked);
        found["entries"].as_array().unwrap().clone()
    }

    fn names(&mut self, asked: Value) -> Vec<String> {
        let found = self.found(asked);
        let names = found.iter().map(|entry| entry["name"].as_str().unwrap());
        names.map(str::to_owned).collect()
    }

    fn import(&mut self, entry: &Value) -> Value {
        let asked = json!({ "id": entry["id"] });
        self.client.ok("media.recentImport", asked)
    }
}

#[test]
fn the_media_of_other_projects_are_found_by_what_they_are() {
    let mut bench = Bench::new();
    let found = bench.found(json!({}));
    assert_eq!(found.len(), 2, "sounds of the library stay out: {found:?}");
    let take = &found[0];
    let wanted = json!({
        "id": take["id"],
        "path": bench.first.join("media/captures/take.mp4"),
        "name": "take",
        "kind": "video",
        "origin": "capture",
        "seconds": 0.5,
        "width": 64.0,
        "height": 36.0,
        "project": { "dir": bench.first, "name": "Test argent" },
        "device": "SIM-IPHONE-16",
        "created": "2026-10-14T10:00:00.000Z",
        "copies": true,
    });
    assert_eq!(*take, wanted);
    assert_eq!(found[1].get("copies"), None);
    for (asked, names) in [
        (json!({ "query": "zzz" }), vec![]),
        (json!({ "kind": "capture" }), vec!["take"]),
        (json!({ "kind": "Video" }), vec!["take", "drone"]),
        (json!({ "kind": "audio" }), vec![]),
        (json!({ "query": "test ARGENT, capture" }), vec!["take"]),
        (json!({ "query": "iphone" }), vec!["take"]),
        (json!({ "limit": 1 }), vec!["take"]),
        (json!({ "limit": -3 }), vec!["take"]),
    ] {
        assert_eq!(bench.names(asked.clone()), names, "{asked}");
    }
}

#[test]
fn the_index_is_written_only_when_it_changes_and_made_anew_when_it_is_broken() {
    let mut bench = Bench::new();
    bench.found(json!({}));
    let file = bench.server.work().join("data/media-index.json");
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("\"width\": 64,\n"), "{text}");
    let written = fs::metadata(&file).unwrap().modified().unwrap();
    bench.found(json!({ "query": "take" }));
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), written);

    fs::write(&file, "[1, {").unwrap();
    assert_eq!(bench.found(json!({})).len(), 2);
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
}

#[test]
fn a_forgotten_project_leaves_its_media_while_their_files_are_there() {
    let mut bench = Bench::new();
    bench.found(json!({}));
    let recents = bench.server.work().join("data/recents.json");
    fs::write(&recents, "[]").unwrap();
    assert_eq!(bench.names(json!({})), ["take", "drone"]);
    fs::remove_file(bench.server.work().join("drone.mp4")).unwrap();
    assert_eq!(bench.names(json!({})), ["take"]);
}

#[test]
fn a_file_of_another_project_is_copied_and_any_other_stays_where_it_is() {
    let mut bench = Bench::new();
    let found = bench.found(json!({}));
    let take = bench.import(&found[0]);
    assert_eq!(
        (&take["name"], &take["copied"]),
        (&json!("take"), &json!(true))
    );
    let drone = bench.import(&found[1]);
    assert_eq!(drone["copied"], false);
    let media = media_of(&bench.second);
    assert_eq!(media[0]["id"], take["mediaId"]);
    assert_eq!(media[0]["path"], "media/imports/take.mp4");
    let source = json!({
        "module": "media.reuse",
        "origin": "capture",
        "from": "Test argent",
        "device": "SIM-IPHONE-16",
    });
    assert_eq!(media[0]["source"], source);
    assert_eq!(
        media[1]["path"],
        json!(bench.server.work().join("drone.mp4"))
    );
    let original = fs::read(bench.first.join("media/captures/take.mp4")).unwrap();
    let copy = fs::read(bench.second.join("media/imports/take.mp4")).unwrap();
    assert_eq!(copy, original);

    assert_eq!(bench.names(json!({})), ["take"], "the original of the copy");
    let again = bench.import(&found[0]);
    assert_eq!(again.get("mediaId"), None, "it was there already");
    assert_eq!(media_of(&bench.second).len(), 2);
    let copies = fs::read_dir(bench.second.join("media/imports")).unwrap();
    assert_eq!(copies.count(), 1);

    project(&bench.server, &mut bench.client, "Third", &[]);
    let found = bench.names(json!({ "kind": "video" }));
    assert_eq!(found, ["drone", "take"], "copies of one file show once");
}

#[test]
fn what_cant_be_imported_is_refused_in_words() {
    let mut bench = Bench::new();
    let gone = json!({ "id": "0000000000000000" });
    let refusal = bench.client.error("media.recentImport", gone);
    assert_eq!(refusal["reason"], "missing");
    assert_eq!(
        refusal["message"],
        "That file isn't in the media index any more."
    );
    let found = bench.found(json!({}));
    bench.client.ok("project.close", json!({}));
    let id = json!({ "id": found[0]["id"] });
    let refusal = bench.client.error("media.recentImport", id);
    assert_eq!(refusal["reason"], "no-project");
}

#[test]
fn a_poster_is_served_for_media_of_the_index_only() {
    let mut bench = Bench::new();
    let found = bench.found(json!({}));
    bench.import(&found[0]);
    let jobs = bench.client.request("media.jobs", json!({}));
    let is_ready = |jobs: &Value| {
        let mut jobs = jobs.as_array().unwrap().iter();
        jobs.all(|job| ["done", "failed"].contains(&job["phase"].as_str().unwrap()))
    };
    bench.client.event_where(jobs, is_ready);
    project(&bench.server, &mut bench.client, "Third", &[]);
    fs::remove_dir_all(&bench.first).unwrap();
    let copy = bench.found(json!({ "query": "take" })).remove(0);
    assert_eq!(
        (&copy["thumb"], &copy["project"]["name"]),
        (&json!(true), &json!("Second"))
    );
    let address = bench.server.listening.address();
    let path = format!("/media/recent-thumb/{}", copy["id"].as_str().unwrap());
    let picture = authorised(address, &path);
    assert_eq!(
        (picture.status, &picture.body[..2]),
        (200, &[0xff, 0xd8][..])
    );
    assert_eq!(http(address, &path, &[]).status, 401);
    for id in ["..%2f..%2frecents", "0000000000000000", "x"] {
        let path = format!("/media/recent-thumb/{id}");
        assert_eq!(authorised(address, &path).status, 404, "{id}");
    }
}

#[test]
fn a_project_file_that_was_tampered_with_gives_nothing_it_shouldnt() {
    let mut bench = Bench::new();
    let bait = project(&bench.server, &mut bench.client, "Bait", &[]);
    let bait = bait.join("project.json");
    project(&bench.server, &mut bench.client, "Open", &[]);
    let media = json!([
        7,
        null,
        { "id": "a", "kind": "video", "path": "/dev/zero" },
        { "id": "b", "kind": "smell", "path": bait },
        { "id": "../../../../secret", "kind": "video", "path": bait, "name": 7, "probe": "x" },
        { "id": "c", "kind": "video", "path": 7 },
    ]);
    let tampered = json!({ "name": ["x"], "media": media, "canvas": 7 });
    fs::write(&bait, tampered.to_string()).unwrap();
    let mut found = bench.found(json!({}));
    found.retain(|entry| entry["project"]["dir"] == json!(bait.parent().unwrap()));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (&found[0]["path"], found[0].get("thumb")),
        (&json!(bait), None)
    );
}

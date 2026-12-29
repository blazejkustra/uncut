//! The search in the footage of every project, over the connection. The transcripts are in the
//! caches already: nothing here is transcribed.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::support::projects::{add, clip, project, transcribed, video};
use crate::support::{Connection, Server, authorised, http};
use serde_json::{Value, json};

/// Somebody speaks of a harbour in "talk", of the project "First", and in "walk", of "Second",
/// which is open.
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
        let mut spoken = |name: &str, id: &str, colour: &str, words: &str| {
            let file = server.work().join(format!("{id}.mp4"));
            clip(&file, colour);
            let folder = project(&server, &mut client, name, &[]);
            transcribed(&folder, &file, words);
            add(&mut client, &[video(id, &file)]);
            folder
        };
        let first = spoken(
            "First",
            "talk",
            "red",
            "we sail from the old harbour at dawn",
        );
        let second = spoken("Second", "walk", "blue", "a walk along the Harbour wall");
        Self {
            server,
            client,
            first,
            second,
        }
    }

    fn search(&mut self, query: &str, this_project: bool) -> Vec<Value> {
        search(&mut self.client, query, this_project)
    }
}

fn search(client: &mut Connection, query: &str, this_project: bool) -> Vec<Value> {
    let asked = json!({ "query": query, "thisProject": this_project });
    let found = client.ok("footage.search", asked);
    found["hits"].as_array().unwrap().clone()
}

fn search_until(
    client: &mut Connection,
    query: &str,
    are_wanted: impl Fn(&[Value]) -> bool,
) -> Vec<Value> {
    let start = Instant::now();
    loop {
        let hits = search(client, query, false);
        if are_wanted(&hits) {
            return hits;
        }
        assert!(start.elapsed() < Duration::from_secs(15), "{hits:?}");
        sleep(Duration::from_millis(50));
    }
}

fn both(hits: &[Value]) -> bool {
    hits.len() == 2
}

fn names(hits: &[Value]) -> Vec<&str> {
    let names = hits.iter().map(|hit| hit["name"].as_str().unwrap());
    names.collect()
}

#[test]
fn what_is_said_in_any_project_is_found_with_its_time() {
    let mut bench = Bench::new();
    let hits = search_until(&mut bench.client, "harbour", both);
    let talk = hits.iter().find(|hit| hit["name"] == "talk").unwrap();
    assert_eq!((&talk["start"], &talk["end"]), (&json!(5.0), &json!(5.5)));
    let words = ["before", "match", "after"].map(|part| talk[part].as_str().unwrap().trim());
    assert_eq!(words, ["we sail from the old", "harbour", "at dawn"]);
    assert_eq!(
        talk["project"],
        json!({ "dir": bench.first, "name": "First" })
    );
    assert_eq!(talk.get("media"), None, "it has to be imported first");
    let walk = hits.iter().find(|hit| hit["name"] == "walk").unwrap();
    assert_eq!(walk["media"], "walk");
    assert_eq!(names(&bench.search("harbour", true)), ["walk"]);
    assert_eq!(names(&bench.search("\"old harbour\"", false)), ["talk"]);
    for nothing in ["", "\"; DROP TABLE clips; --", "\"", "NEAR(", "*"] {
        assert_eq!(
            bench.search(nothing, false),
            Vec::<Value>::new(),
            "{nothing}"
        );
    }
    assert_eq!(bench.search("harbour", false).len(), 2);
}

#[test]
fn a_hit_of_another_project_comes_in_through_the_recent_media() {
    let mut bench = Bench::new();
    let talk = search_until(&mut bench.client, "dawn", |hits| hits.len() == 1).remove(0);
    let imported = json!({ "id": talk["recent"] });
    let imported = bench.client.ok("media.recentImport", imported);
    let is_here = |hits: &[Value]| hits.iter().any(|hit| hit["media"] == imported["mediaId"]);
    let hits = search_until(&mut bench.client, "dawn", is_here);
    assert_eq!(hits.len(), 1, "one file shows once");
}

#[test]
fn the_status_counts_the_clips_and_a_run_with_nothing_to_do_ends() {
    let mut bench = Bench::new();
    let status = bench.client.request("footage.status", json!({}));
    let is_known = |status: &Value| status["everywhere"] == 2;
    let known = bench.client.event_where(status, is_known);
    let shown = ["phase", "clips", "indexed"].map(|part| &known[part]);
    assert_eq!(shown, [&json!("idle"), &json!(1), &json!(1)]);
    assert_eq!(bench.client.ok("footage.start", json!({})), Value::Null);
    assert_eq!(bench.client.ok("footage.cancel", json!({})), Value::Null);
    let jobs = bench.client.request("analysis.jobs", json!({}));
    assert_eq!(
        bench.client.event(jobs),
        json!([]),
        "nobody asked for a transcript"
    );
}

#[test]
fn a_moment_has_a_picture_and_only_clips_of_the_index_do() {
    let mut bench = Bench::new();
    let hits = search_until(&mut bench.client, "harbour", both);
    let fingerprint = hits[0]["fingerprint"].as_str().unwrap().to_owned();
    let address = bench.server.listening.address();
    let path = format!("/media/footage-thumb/{fingerprint}/0");
    let picture = authorised(address, &path);
    assert_eq!(
        (picture.status, &picture.body[..2]),
        (200, &[0xff, 0xd8][..])
    );
    let kept = bench.server.work().join("data/footage-index/thumbs");
    let count = |folder: &Path| fs::read_dir(folder).unwrap().count();
    assert_eq!(count(&kept), 1, "no unfinished picture stays");
    assert_eq!(authorised(address, &path).body, picture.body);
    assert_eq!(http(address, &path, &[]).status, 401);
    for bad in [
        format!("{}/0", "0".repeat(32)),
        "..%2f..%2frecents.json/0".to_owned(),
        format!("{fingerprint}/x"),
        fingerprint,
    ] {
        let path = format!("/media/footage-thumb/{bad}");
        assert_eq!(authorised(address, &path).status, 404, "{bad}");
    }
    assert_eq!(count(&kept), 1);
}

#[test]
fn the_index_is_there_after_a_restart_and_a_broken_one_is_made_anew() {
    let mut bench = Bench::new();
    search_until(&mut bench.client, "harbour", both);
    let Bench { server, second, .. } = bench;
    let Server {
        folder,
        listening,
        service,
    } = server;
    drop((listening, service));
    let index = folder.path().join("data/footage-index.db");
    assert!(index.exists());
    let search_again = || {
        let service = crate::support::service(folder.path());
        let listening = service.listen(crate::support::access()).unwrap();
        let mut client = Connection::to(listening.address(), crate::support::TOKEN);
        client.ok("project.open", json!({ "dir": second }));
        search_until(&mut client, "harbour", both);
    };
    search_again();
    fs::write(&index, "this is no database").unwrap();
    search_again();
}

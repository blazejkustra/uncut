use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::support::{Connection, Server, insert_title, read_project, titles};
use serde_json::{Value, json};

const A_SECOND: Duration = Duration::from_secs(1);

struct Film {
    server: Server,
    client: Connection,
    folder: std::path::PathBuf,
    stream: u64,
}

/// A project with one title and a client that follows it.
fn film() -> Film {
    let server = Server::start();
    let mut client = server.connect();
    let folder = server.film(&mut client);
    client.ok("project.edit", json!({ "ops": [insert_title("a", 0)] }));
    let stream = client.request("project.subscribe", json!({}));
    assert_eq!(client.event(stream)["revision"], 1);
    Film {
        server,
        client,
        folder,
        stream,
    }
}

impl Film {
    fn next(&mut self) -> Value {
        self.client.event(self.stream)
    }

    /// Whether nothing comes for a while: an edit made afterwards is the next event.
    fn assert_quiet(&mut self, since: u64) {
        std::thread::sleep(Duration::from_millis(1500));
        let ops = json!([{ "op": "update_item", "item": "a", "set": { "text": "quiet" } }]);
        self.client.ok("project.edit", json!({ "ops": ops }));
        assert_eq!(self.next()["revision"], since + 1);
    }
}

fn renamed(folder: &Path, name: &str) -> String {
    let mut project = read_project(folder);
    project["name"] = name.into();
    serde_json::to_string_pretty(&project).unwrap()
}

fn replace_whole(folder: &Path, text: &str) {
    let beside = folder.join("project.json.new");
    fs::write(&beside, text).unwrap();
    fs::rename(beside, folder.join("project.json")).unwrap();
}

#[test]
fn a_replaced_file_shows_within_a_second_every_time() {
    let mut film = film();
    for (at, name) in ["One", "Two", "Three"].into_iter().enumerate() {
        let start = Instant::now();
        replace_whole(&film.folder, &renamed(&film.folder, name));
        let event = film.next();
        let took = start.elapsed();
        assert!(took < A_SECOND, "{took:?}");
        assert_eq!(event["project"]["name"], name);
        assert_eq!(event["revision"], at + 2);
        assert_eq!(event["canUndo"], false);
        let stop = event["undoStop"].as_str().unwrap_or_default();
        assert!(!stop.is_empty(), "undo says why it stops here");
    }
}

#[test]
fn a_file_written_in_place_shows_within_a_second() {
    let mut film = film();
    for name in ["One", "Two"] {
        let start = Instant::now();
        fs::write(
            film.folder.join("project.json"),
            renamed(&film.folder, name),
        )
        .unwrap();
        assert_eq!(film.next()["project"]["name"], name);
        assert!(start.elapsed() < A_SECOND, "{:?}", start.elapsed());
    }
}

#[test]
fn our_own_saves_and_other_files_are_no_news() {
    let mut film = film();
    for number in 1..5 {
        let op = insert_title(&format!("t{number}"), number * 30);
        film.client.ok("project.edit", json!({ "ops": [op] }));
        assert_eq!(film.next()["revision"], number + 1);
    }
    fs::write(film.folder.join("notes.txt"), "mine").unwrap();
    fs::write(film.folder.join("media").join("a.txt"), "mine").unwrap();
    film.assert_quiet(5);
}

#[test]
fn another_layout_of_the_same_project_is_no_news_and_can_be_saved_over() {
    let mut film = film();
    let same = read_project(&film.folder).to_string();
    fs::write(film.folder.join("project.json"), same).unwrap();
    film.assert_quiet(1);
}

#[test]
fn a_half_written_file_is_waited_for() {
    let mut film = film();
    let text = renamed(&film.folder, "Whole");
    let (first, rest) = text.split_at(text.len() / 2);
    let path = film.folder.join("project.json");
    fs::write(&path, first).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(rest.as_bytes()).unwrap();
    let event = film.next();
    assert_eq!(event["project"]["name"], "Whole");
    assert_eq!(event.get("fileProblem"), None, "half a file was reported");
}

#[test]
fn a_file_that_is_no_project_is_refused_and_the_open_one_stays() {
    let mut film = film();
    let good = renamed(&film.folder, "Good");
    let mut bad = read_project(&film.folder);
    bad["tracks"] = "none".into();
    for (text, reason) in [
        ("{ \"format\": ".to_string(), "ends in the middle"),
        (bad.to_string(), "its tracks must be a list"),
        ("[]".to_string(), "The project must be a group of values"),
    ] {
        replace_whole(&film.folder, &text);
        let event = film.next();
        let problem = event["fileProblem"].as_str().unwrap_or_default();
        assert!(problem.contains(reason), "{problem}");
        assert_eq!(event["revision"], 1);
        assert_eq!(titles(&event), ["a"]);
        let edit = json!({ "ops": [insert_title("b", 60)] });
        let refused = film.client.error("project.edit", edit);
        assert_eq!(refused["reason"], "changed-on-disk");
        let on_disk = fs::read_to_string(film.folder.join("project.json")).unwrap();
        assert_eq!(on_disk, text, "the user's file is theirs");
    }
    replace_whole(&film.folder, &good);
    let event = film.next();
    assert_eq!(event["project"]["name"], "Good");
    assert_eq!(event.get("fileProblem"), None);
    film.client
        .ok("project.edit", json!({ "ops": [insert_title("b", 60)] }));
}

#[test]
fn a_removed_file_is_told_and_welcome_back() {
    let mut film = film();
    let path = film.folder.join("project.json");
    let text = fs::read_to_string(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let event = film.next();
    assert!(
        event["fileProblem"]
            .as_str()
            .unwrap_or_default()
            .contains("isn't there any more")
    );
    fs::write(&path, text).unwrap();
    let event = film.next();
    assert_eq!(event.get("fileProblem"), None);
    assert_eq!(event["revision"], 1);
}

#[test]
fn a_closed_project_is_watched_no_more() {
    let mut film = film();
    film.client.ok("project.close", json!({}));
    assert_eq!(film.next(), Value::Null);
    replace_whole(&film.folder, &renamed(&film.folder, "Later"));
    std::thread::sleep(A_SECOND);
    let other = json!({ "parentDir": film.server.work(), "name": "Other" });
    film.client.ok("project.create", other);
    assert_eq!(film.next()["project"]["name"], "Other");
}

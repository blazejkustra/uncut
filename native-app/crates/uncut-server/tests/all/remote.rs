//! What a window on another computer needs besides the methods: folders to choose from, uploads and
//! downloads.

use std::fs;
use std::io::Write;
use std::net::TcpStream;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::support::{Answer, Server, TOKEN, authorised, http, send};

fn upload(server: &Server, method: &str, target: &str, length: usize, body: &[u8]) -> Answer {
    let headers = [
        ("Authorization", &*format!("Bearer {TOKEN}")),
        ("Content-Length", &*length.to_string()),
    ];
    send(server.listening.address(), method, target, &headers, body)
}

/// Sends the head and the start of a file. The rest never comes when the stream is dropped.
fn begin(server: &Server, method: &str, target: &str, length: usize, start: &[u8]) -> TcpStream {
    let mut stream = TcpStream::connect(server.listening.address()).unwrap();
    let head = format!(
        "{method} {target} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {TOKEN}\r\n\
         Content-Length: {length}\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(start).unwrap();
    stream
}

fn wait_until(is_so: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn json_of(answer: &Answer) -> Value {
    serde_json::from_slice(&answer.body)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&answer.body)))
}

#[test]
fn a_folder_is_listed_folders_first_and_without_what_is_hidden() {
    let server = Server::start();
    let mut client = server.connect();
    server.film(&mut client);
    let folder = server.work().join("footage");
    fs::create_dir_all(folder.join("B-roll")).unwrap();
    fs::write(folder.join("a.mov"), "movie").unwrap();
    fs::write(folder.join(".hidden"), "").unwrap();
    std::os::unix::fs::symlink(server.work().join("Film.uncut"), folder.join("z")).unwrap();
    let listed = client.ok("files.list", json!({ "dir": folder }));
    assert_eq!(listed["parent"], json!(server.work()));
    let entries = json!([
        { "name": "B-roll", "kind": "dir" },
        { "name": "z", "kind": "dir", "project": true },
        { "name": "a.mov", "kind": "file", "size": 5 },
    ]);
    assert_eq!(listed["entries"], entries);
    for (dir, reason) in [
        (json!("footage"), "invalid-path"),
        (json!(folder.join("gone")), "missing"),
        (json!(folder.join("a.mov")), "not-a-folder"),
    ] {
        let refused = client.error("files.list", json!({ "dir": dir }));
        assert_eq!(
            (&refused["_tag"], &refused["reason"]),
            (&json!("FilesError"), &json!(reason))
        );
    }
}

#[test]
fn an_upload_that_broke_off_goes_on_where_it_stopped() {
    let server = Server::start();
    let mut client = server.connect();
    let id = "0123456789abcdef0123456789abcdef";
    let part = |offset: usize| format!("/api/upload/{id}?name=clip.mov&size=10&offset={offset}");
    let before = upload(&server, "PUT", &part(0), 10, b"0123456789");
    assert_eq!(before.status, 409);
    let folder = server.film(&mut client).join("media/uploads");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("clip.mov"), "another").unwrap();

    drop(begin(&server, "PUT", &part(0), 10, b"0123"));
    let address = server.listening.address();
    let progress = || json_of(&authorised(address, &format!("/api/upload/{id}")));
    wait_until(|| progress() == json!({ "offset": 4 }));
    assert_eq!(
        upload(&server, "PUT", &part(0), 10, b"0123456789").status,
        409
    );
    let whole = upload(&server, "PUT", &part(4), 6, b"456789");
    let place = folder.join("clip 2.mov");
    assert_eq!(json_of(&whole), json!({ "path": place }));
    assert_eq!(fs::read(&place).unwrap(), b"0123456789");
    assert_eq!(fs::read(folder.join("clip.mov")).unwrap(), b"another");
    assert_eq!(progress(), json!({ "path": place }));
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
}

#[test]
fn a_whole_file_is_uploaded_in_one_request_and_nothing_stays_of_a_broken_one() {
    let server = Server::start();
    let mut client = server.connect();
    let film = server.film(&mut client);
    let target = "/api/upload?name=..%2F..%2Fz%C5%BCe.mov";
    let sent = upload(&server, "POST", target, 5, b"movie");
    let place = film.join("media/uploads/zże.mov");
    assert_eq!(json_of(&sent), json!({ "path": place }));
    assert_eq!(fs::read(&place).unwrap(), b"movie");
    let count = || fs::read_dir(film.join("media/uploads")).unwrap().count();
    let broken = begin(&server, "POST", target, 50, b"movie");
    wait_until(|| count() == 2);
    drop(broken);
    wait_until(|| count() == 1);
    assert_eq!(
        http(server.listening.address(), "/api/upload/x", &[]).status,
        401
    );
}

#[test]
fn only_a_finished_export_is_downloaded_whole_or_from_where_it_stopped() {
    let server = Server::start();
    let mut client = server.connect();
    server.film(&mut client);
    let title = json!({ "op": "insert_item", "track": "text", "item": {
        "id": "title", "type": "text", "start": 0, "duration": 5, "text": "Title",
        "style": { "preset": "text.title" },
    } });
    client.ok("project.edit", json!({ "ops": [title] }));
    let output = server.work().join("Mój film.mp4");
    let asked = json!({ "output": output, "quality": "draft", "loudness": "off" });
    let started = client.ok("export.start", asked);
    let target = format!("/api/export/{}", started["jobId"].as_str().unwrap());
    let address = server.listening.address();
    let jobs = client.request("export.jobs", json!({}));
    client.event_where(jobs, |jobs| jobs[0]["phase"] == "done");

    let video = fs::read(&output).unwrap();
    let whole = authorised(address, &target);
    assert_eq!((whole.status, &whole.body), (200, &video));
    assert!(
        whole
            .headers
            .contains("attachment; filename*=utf-8''m%c3%b3j%20film%2emp4")
    );
    let headers = [
        ("Authorization", &*format!("Bearer {TOKEN}")),
        ("Range", "bytes=100-"),
    ];
    let rest = http(address, &target, &headers);
    assert_eq!((rest.status, &*rest.body), (206, &video[100..]));
    assert_eq!(authorised(address, "/api/export/other").status, 404);
}

#[test]
fn a_window_elsewhere_gets_what_is_made_of_the_footage() {
    let server = Server::start();
    let mut client = server.connect();
    let film = server.film(&mut client);
    fs::create_dir_all(film.join("graphics")).unwrap();
    fs::write(film.join("graphics/card.js"), "graphic").unwrap();
    let address = server.listening.address();
    let graphic = authorised(address, "/media/made/graphic/card.js");
    assert_eq!((graphic.status, &*graphic.body), (200, &b"graphic"[..]));
    let tag = graphic
        .headers
        .lines()
        .find_map(|line| line.strip_prefix("etag: "));
    let headers = [
        ("Authorization", &*format!("Bearer {TOKEN}")),
        ("If-None-Match", tag.unwrap()),
    ];
    assert_eq!(
        http(address, "/media/made/graphic/card.js", &headers).status,
        304
    );
    for other in [
        "graphic/../project.json",
        "graphic/%2e%2e/project.json",
        "x/a",
        "peaks/m-a",
    ] {
        let answer = authorised(address, &format!("/media/made/{other}"));
        assert_eq!(answer.status, 404, "{other}");
    }
    std::thread::sleep(Duration::from_millis(20));
    fs::write(film.join("graphics/card.js"), "changed").unwrap();
    assert_eq!(
        http(address, "/media/made/graphic/card.js", &headers).body,
        b"changed"
    );
}

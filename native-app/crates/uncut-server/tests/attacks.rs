mod support;

use std::fs;
use std::net::TcpStream;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use support::{Connection, Server, TOKEN, access, authorised, http, insert_title};
use uncut_server::Access;

const PICTURE: &[u8] = include_bytes!("support/pixel.png");
const UPGRADE: [(&str, &str); 4] = [
    ("Upgrade", "websocket"),
    ("Connection", "Upgrade"),
    ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ("Sec-WebSocket-Version", "13"),
];

/// A project that lists a picture of the test's folder, brought in through the front door.
fn film_with_picture(server: &Server, client: &mut Connection) -> (PathBuf, String) {
    let folder = server.film(client);
    let picture = server.work().join("still.png");
    fs::write(&picture, PICTURE).unwrap();
    let jobs = client.request("media.jobs", json!({}));
    client.ok("media.import", json!({ "paths": [picture] }));
    let done = client.event_where(jobs, |jobs| jobs[0]["phase"] == "done");
    let id = done[0]["result"]["imported"][0]["id"].as_str();
    (folder, id.expect("the picture came in").to_string())
}

#[test]
fn every_route_wants_the_token() {
    let server = Server::start();
    let address = server.listening.address();
    let wrong = format!("Bearer {}", TOKEN.to_uppercase());
    for route in [
        "/",
        "/ws",
        "/api/ping",
        "/media/file/a",
        "/media/thumb/a",
        "/no/such",
    ] {
        assert_eq!(http(address, route, &[]).status, 401, "{route}");
        let refused = http(address, route, &[("Authorization", &wrong)]);
        assert_eq!(refused.status, 401, "{route}");
    }
    assert_eq!(authorised(address, "/no/such").status, 404);
    let ping = authorised(address, "/api/ping");
    let ping: Value = serde_json::from_slice(&ping.body).unwrap();
    assert_eq!(ping["ok"], true);
    let query = format!("/api/ping?token={TOKEN}");
    assert_eq!(http(address, &query, &[]).status, 200);
}

#[test]
fn a_page_of_the_web_gets_neither_files_nor_a_socket() {
    let server = Server::start();
    let address = server.listening.address();
    let target = format!("/ws?token={TOKEN}");
    let from = |origin| {
        let mut headers = UPGRADE.to_vec();
        headers.push(("Origin", origin));
        http(address, &target, &headers).status
    };
    assert_eq!(from("https://evil.example"), 403);
    assert_eq!(from("http://127.0.0.1.evil.example"), 403);
    let ping = format!("/api/ping?token={TOKEN}");
    let page = [("Origin", "https://evil.example")];
    assert_eq!(http(address, &ping, &page).status, 403);
    let own = [("Origin", "http://localhost:5173")];
    assert_eq!(http(address, &ping, &own).status, 200);
}

#[test]
fn guessing_the_token_is_stopped_and_the_owner_still_gets_in() {
    let server = Server::start();
    let address = server.listening.address();
    let guess = |number| http(address, &format!("/api/ping?token=guess{number}"), &[]).status;
    let cross_site = [("Sec-Fetch-Site", "cross-site")];
    for _ in 0..20 {
        assert_eq!(http(address, "/api/ping?token=x", &cross_site).status, 403);
        assert_eq!(http(address, "/api/ping", &[]).status, 401);
    }
    assert!((0..10).all(|number| guess(number) == 401));
    assert_eq!(guess(10), 429);
    assert_eq!(authorised(address, "/api/ping").status, 200);
    server.connect().ok("server.hello", json!({}));
}

#[test]
fn only_media_of_the_open_project_is_served() {
    let server = Server::start();
    let address = server.listening.address();
    let mut client = server.connect();
    let (folder, id) = film_with_picture(&server, &mut client);
    let file = authorised(address, &format!("/media/file/{id}"));
    assert_eq!((file.status, file.body.as_slice()), (200, PICTURE));
    let part = [
        ("Authorization", &*format!("Bearer {TOKEN}")),
        ("Range", "bytes=1-3"),
    ];
    let part = http(address, &format!("/media/file/{id}"), &part);
    assert_eq!(
        (part.status, part.body.as_slice()),
        (206, b"PNG".as_slice())
    );
    assert!(part.headers.contains("content-range: bytes 1-3/"));
    for target in [
        "/media/file/project.json",
        "/media/file/../project.json",
        "/media/file/%2e%2e/project.json",
        "/media/file/..%2f..%2fproject.json",
        "/media/file//etc/passwd",
        "/media/file/%2fetc%2fpasswd",
        "/media/file/still.png",
        &format!("/media/file/{id}/../../project.json"),
        &format!("/media/file/{id}%00"),
        &format!("/media/file/{id}/"),
        "/media/thumb/../../project.json",
        "/media/thumb/..%2f..%2f..%2fproject.json",
        "/media/../project.json",
        "/project.json",
    ] {
        assert_eq!(authorised(address, target).status, 404, "{target}");
    }
    client.ok("project.undo", json!({}));
    let undone = authorised(address, &format!("/media/file/{id}"));
    assert_eq!(
        undone.status, 200,
        "a player may still read what undo took out"
    );
    client.ok("project.close", json!({}));
    assert_eq!(
        authorised(address, &format!("/media/file/{id}")).status,
        404
    );
    let open = json!({ "dir": folder.display().to_string() });
    client.ok("project.open", open);
    let forgotten = authorised(address, &format!("/media/file/{id}"));
    assert_eq!(forgotten.status, 404, "this opening never listed it");
}

#[test]
fn a_poster_that_links_out_of_the_project_is_not_served() {
    let server = Server::start();
    let address = server.listening.address();
    let mut client = server.connect();
    let (folder, id) = film_with_picture(&server, &mut client);
    let target = format!("/media/thumb/{id}");
    assert_eq!(
        client.ok("media.thumbnails", json!({})),
        json!([id]),
        "needs ffmpeg"
    );
    let served = authorised(address, &target);
    assert_eq!(served.status, 200);
    assert!(served.body.starts_with(&[0xFF, 0xD8]));
    let posters = fs::read_dir(folder.join(".cache/thumbs")).unwrap();
    let secret = server.work().join("secret.txt");
    fs::write(&secret, "secret").unwrap();
    for poster in posters.flatten() {
        fs::remove_file(poster.path()).unwrap();
        symlink(&secret, poster.path()).unwrap();
    }
    assert_eq!(authorised(address, &target).status, 404);
}

#[test]
fn nothing_of_a_project_is_written_through_a_link_that_leads_out() {
    let server = Server::start();
    let mut client = server.connect();
    let folder = server.film(&mut client);
    let elsewhere = server.work().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let link = server.work().join("link.uncut");
    symlink(&folder, &link).unwrap();
    symlink(&elsewhere, folder.join("exports")).unwrap();
    symlink(elsewhere.join("brief.json"), folder.join("brief.json")).unwrap();
    for project in [&folder, &link] {
        for (method, name) in [
            ("export.start", "exports/film.mp4"),
            ("export.subtitles", "exports/film.srt"),
        ] {
            let output = project.join(name);
            let asked = json!({ "output": output, "quality": "draft", "loudness": "off" });
            let refused = client.error(method, asked);
            assert_eq!(refused["reason"], "invalid-path", "{method}: {refused}");
            let message = refused["message"].as_str().unwrap();
            assert!(message.contains(name), "{message}");
        }
    }
    let brief = json!({
        "film": "A launch", "audience": "Walkers", "duration": "20 s", "visual": "Calm",
        "formats": [], "assets": [], "hardLines": [], "deliverables": [],
    });
    let refused = client.error("agent.planSave", json!({ "brief": brief }));
    assert!(
        refused.to_string().contains("leads out of the project"),
        "{refused}"
    );
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);

    client.ok("project.close", json!({}));
    let project = fs::read(folder.join("project.json")).unwrap();
    fs::write(elsewhere.join("theirs.json"), &project).unwrap();
    fs::remove_file(folder.join("project.json")).unwrap();
    symlink(elsewhere.join("theirs.json"), folder.join("project.json")).unwrap();
    let refused = client.error("project.open", json!({ "dir": folder }));
    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("\"project.json\" leads out"), "{message}");
    assert_eq!(fs::read(elsewhere.join("theirs.json")).unwrap(), project);
}

#[test]
fn a_media_that_is_a_pipe_or_a_folder_is_not_opened() {
    let server = Server::start();
    let address = server.listening.address();
    let mut client = server.connect();
    let (_, id) = film_with_picture(&server, &mut client);
    let picture = server.work().join("still.png");
    fs::remove_file(&picture).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&picture).status();
    assert!(made.unwrap().success());
    assert_eq!(
        authorised(address, &format!("/media/file/{id}")).status,
        404
    );
    fs::remove_file(&picture).unwrap();
    fs::create_dir(&picture).unwrap();
    assert_eq!(
        authorised(address, &format!("/media/file/{id}")).status,
        404
    );
}

#[test]
fn names_of_projects_never_lead_elsewhere() {
    let server = Server::start();
    let mut client = server.connect();
    let parent = server.work();
    for name in [
        "",
        ".",
        "..",
        "../out",
        "a/b",
        "/tmp/x",
        "a\u{0}b",
        ".hidden/../x",
    ] {
        let new = json!({ "parentDir": parent, "name": name });
        let refused = client.error("project.create", new);
        assert_eq!(refused["reason"], "invalid-name", "{name:?}");
    }
    let new = json!({ "parentDir": "relative", "name": "A" });
    assert_eq!(
        client.error("project.create", new)["reason"],
        "invalid-path"
    );
    let mut made = fs::read_dir(&parent).unwrap().flatten();
    let made = made.find(|entry| entry.file_name() != "data");
    assert!(made.is_none(), "{made:?}");
}

#[test]
fn a_connection_that_breaks_the_protocol_ends_alone() {
    let server = Server::start();
    let mut friend = server.connect();
    server.film(&mut friend);
    let address = server.listening.address();
    for first in ["{}", "[]", "nonsense", r#"{"id":1,"method":"project.get"}"#] {
        let mut stranger = Connection::before_hello(address, TOKEN);
        stranger.send_text(first);
        assert_eq!(stranger.try_receive(), None, "{first}");
    }
    let deep = "[".repeat(100_000);
    let endless = format!("\"{}\"", "a".repeat(17 * 1024 * 1024));
    for frame in [
        "nonsense",
        "{}",
        r#"{"id":-1,"method":"x"}"#,
        &deep,
        &endless,
    ] {
        let mut stranger = server.connect();
        stranger.send_text(frame);
        stranger.wait_for_close();
    }
    friend.ok("project.edit", json!({ "ops": [insert_title("a", 0)] }));
}

#[test]
fn another_protocol_is_refused_in_words() {
    let server = Server::start();
    let mut stranger = Connection::before_hello(server.listening.address(), TOKEN);
    stranger.send(&json!({ "protocol": 99, "app": "9.0.0" }));
    let welcome = stranger.receive();
    let error = &welcome["error"];
    assert_eq!(error["reason"], "other-protocol");
    let message = error["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("version 1") && message.contains("version 99"),
        "{message}"
    );
    assert_eq!(stranger.try_receive(), None);
}

#[test]
fn a_client_that_never_reads_holds_up_nobody() {
    let server = Server::start();
    let mut client = server.connect();
    server.film(&mut client);
    let mut lazy = server.connect();
    lazy.request("project.subscribe", json!({}));
    lazy.send(&json!({ "id": 1, "credit": 1_000_000 }));
    let text = "x".repeat(60_000);
    for number in 0..150 {
        let ops = json!([{ "op": "update_project", "set": { "name": format!("Film {number}") } }]);
        client.ok("project.edit", json!({ "ops": ops, "summary": text }));
    }
    assert_eq!(client.ok("project.get", json!({}))["revision"], 150);
}

#[test]
fn a_connection_that_says_nothing_is_not_kept_waiting_for_others() {
    let server = Server::start();
    let address = server.listening.address();
    let idle: Vec<_> = (0..50)
        .map(|_| TcpStream::connect(address).unwrap())
        .collect();
    assert_eq!(authorised(address, "/api/ping").status, 200);
    drop(idle);
}

#[test]
fn origins_that_were_allowed_get_in_and_no_others() {
    let server = Server::start();
    let allowed = Access {
        allowed_origins: vec!["https://studio.example".to_string()],
        ..access()
    };
    let listening = server.service.listen(allowed).unwrap();
    let ping = format!("/api/ping?token={TOKEN}");
    let status = |origin| http(listening.address(), &ping, &[("Origin", origin)]).status;
    assert_eq!(status("https://studio.example"), 200);
    assert_eq!(status("https://studio.example.evil"), 403);
    drop(listening);
    std::thread::sleep(Duration::from_millis(50));
}

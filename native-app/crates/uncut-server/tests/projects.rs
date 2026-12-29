mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use support::{Server, insert_title, titles};
use uncut_model::JsonField;
use uncut_protocol::{
    Edit, Nothing, ProjectClose, ProjectCreate, ProjectEdit, ProjectGet, ProjectSubscribe,
    ProjectUndo, RecentsList, call, subscribe,
};

#[test]
fn two_clients_see_each_others_edits_in_order() {
    let server = Server::start();
    let (mut one, mut two) = (server.connect(), server.connect());
    server.film(&mut one);
    let streams = [
        one.request("project.subscribe", json!({})),
        two.request("project.subscribe", json!({})),
    ];
    let edits = 20;
    for number in 0..edits {
        let client = if number % 2 == 0 { &mut one } else { &mut two };
        let op = insert_title(&format!("t{number}"), number * 30);
        client.request("project.edit", json!({ "ops": [op] }));
    }
    let see = |client: &mut support::Connection, stream| -> Vec<Value> {
        let mut seen = Vec::new();
        while seen.last().map(titles).unwrap_or_default().len() < edits as usize {
            seen.push(client.event(stream));
        }
        seen
    };
    let seen = [see(&mut one, streams[0]), see(&mut two, streams[1])];
    for seen in &seen {
        let revisions: Vec<_> = seen.iter().map(|it| it["revision"].as_u64()).collect();
        assert!(revisions.is_sorted(), "{revisions:?}");
        assert_eq!(revisions.last(), Some(&Some(u64::from(edits))));
    }
    assert_eq!(seen[0].last(), seen[1].last());
}

#[test]
fn an_edit_that_knows_a_later_revision_than_the_project_is_refused() {
    let server = Server::start();
    let mut client = server.connect();
    server.film(&mut client);
    let edit = json!({ "ops": [insert_title("a", 0)], "baseRevision": 7 });
    let refused = client.error("project.edit", edit);
    assert_eq!(refused["_tag"], "EditRefused");
    assert_eq!(refused["details"][0]["code"], "base-revision");
}

#[test]
fn an_answer_comes_after_the_event_it_made() {
    let server = Server::start();
    let mut client = server.connect();
    server.film(&mut client);
    let stream = client.request("project.subscribe", json!({}));
    client.event(stream);
    let edit = client.request("project.edit", json!({ "ops": [insert_title("a", 0)] }));
    let (first, second) = (client.receive(), client.receive());
    assert_eq!(
        (&first["id"], &second["id"]),
        (&json!(stream), &json!(edit))
    );
    assert_eq!(first["event"], second["ok"]);
}

#[test]
fn a_stream_waits_for_credit_and_ends_when_cancelled() {
    let server = Server::start();
    let mut client = server.connect();
    client.grants_credit = false;
    server.film(&mut client);
    let stream = client.request("project.subscribe", json!({}));
    for number in 0..30 {
        client.ok(
            "project.edit",
            json!({ "ops": [insert_title(&format!("t{number}"), number * 30)] }),
        );
    }
    let seen: Vec<_> = (0..16)
        .map(|_| client.event(stream)["revision"].clone())
        .collect();
    assert_eq!(seen, (0..16).map(Value::from).collect::<Vec<_>>());
    client.send(&json!({ "id": stream, "credit": 2 }));
    assert_eq!(client.event(stream)["revision"], 16);
    assert_eq!(client.event(stream)["revision"], 17);
    client.send(&json!({ "id": stream, "cancel": true }));
    assert_eq!(client.receive(), json!({ "id": stream, "end": null }));
    client.ok("project.undo", json!({}));
}

#[test]
fn a_project_open_in_another_server_is_refused_at_once() {
    let (first, second) = (Server::start(), Server::start());
    let mut client = first.connect();
    let film = first.film(&mut client);
    let open = json!({ "dir": film.display().to_string() });
    let refused = second.connect().error("project.open", open.clone());
    assert_eq!(refused["reason"], "open-elsewhere");
    assert_eq!(refused["holderPid"], std::process::id());
    client.ok("project.close", json!({}));
    second.connect().ok("project.open", open);
}

#[test]
fn opening_a_project_again_keeps_it_and_a_refused_one_leaves_it_open() {
    let server = Server::start();
    let mut client = server.connect();
    let film = server.film(&mut client);
    client.ok("project.edit", json!({ "ops": [insert_title("a", 0)] }));
    let again = client.ok("project.open", json!({ "dir": film.display().to_string() }));
    assert_eq!(again["revision"], 1);
    assert_eq!(again["canUndo"], true);
    let nowhere = server.work().join("nowhere.uncut").display().to_string();
    assert_eq!(
        client.error("project.open", json!({ "dir": nowhere }))["reason"],
        "missing"
    );
    assert_eq!(
        client.error("project.open", json!({ "dir": "a/b" }))["reason"],
        "invalid-path"
    );
    assert_eq!(
        client.ok("project.get", json!({}))["dir"],
        film.display().to_string()
    );
}

#[test]
fn methods_of_later_versions_are_not_available() {
    let server = Server::start();
    let mut client = server.connect();
    for method in uncut_protocol::ALL_METHODS.into_iter().chain(["no.such"]) {
        let answer = client.call(method, json!("not an object"));
        let reason = &answer["error"]["reason"];
        let is_here = reason == "invalid-request";
        assert!(is_here || reason == "not-available", "{method}: {answer}");
    }
    let refused = client.error("no.such", json!({}));
    let message = "no.such isn't available in this version of Uncut.";
    let wire = json!({ "_tag": "NotAvailable", "reason": "not-available", "message": message });
    assert_eq!(refused, wire);
}

#[test]
fn the_window_gets_the_same_project_without_a_socket() {
    let server = Server::start();
    let client = server.service.client();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let new = serde_json::from_value(json!({ "parentDir": server.work(), "name": "Film" }));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&seen);
    let subscription = subscribe::<ProjectSubscribe>(&client, Nothing {}, move |event| {
        kept.lock()
            .unwrap()
            .push(event.unwrap().map(|it| it.revision));
    });
    let created = call::<ProjectCreate>(&client, new.unwrap());
    let op = uncut_model::Op::from_value(insert_title("a", 0)).unwrap();
    let edit = Edit {
        ops: vec![op],
        base_revision: Some(0),
        summary: None,
        keeps_people: None,
    };
    let edited = call::<ProjectEdit>(&client, edit);
    let undone = call::<ProjectUndo>(&client, Nothing {});
    let now = call::<ProjectGet>(&client, Nothing {});
    runtime.block_on(async {
        assert_eq!(created.await.unwrap().revision, 0);
        assert_eq!(edited.await.unwrap().revision, 1);
        assert_eq!(undone.await.unwrap().revision, 2);
        let now = now.await.unwrap();
        assert!(now.can_redo && !now.can_undo);
        assert_eq!(
            call::<RecentsList>(&client, Nothing {})
                .await
                .unwrap()
                .len(),
            1
        );
        call::<ProjectClose>(&client, Nothing {}).await.unwrap();
    });
    let whole = [None, Some(0), Some(1), Some(2), None];
    let start = std::time::Instant::now();
    while *seen.lock().unwrap() != whole {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            seen.lock().unwrap()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(subscription);
}

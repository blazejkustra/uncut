//! A chat finishes the copy that it made in another shape, and the film it came from stays as it is.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::agent_processes::Running;
use crate::support::talk::{Talk, call, edit, helpers, read};
use crate::support::{Server, insert_title, read_project, titles};
use serde_json::{Value, json};

const COPY: &str = "Film 9x16";

fn of(project: &str, mut step: Value) -> Value {
    step["args"]["project"] = project.into();
    step
}

fn in_copy(step: Value) -> Value {
    of(COPY, step)
}

fn make_copy() -> Value {
    call(
        "format_change",
        json!({ "format": "9:16", "where": "copy" }),
    )
}

fn moved(title: &str, y: u32, summary: &str) -> Value {
    let place = json!({ "x": 100, "y": y });
    let op = json!({ "op": "update_item", "item": title, "set": { "transform": place } });
    edit(&[op], summary)
}

/// A film with one title.
fn film(plan: &Value) -> Talk {
    let mut talk = Talk::new(plan, &[]);
    let ops = json!([insert_title("one", 0)]);
    talk.client.ok("project.edit", json!({ "ops": ops }));
    talk
}

fn copy_of(talk: &Talk) -> PathBuf {
    talk.film.with_file_name(format!("{COPY}.uncut"))
}

fn item<'a>(project: &'a Value, id: &str) -> &'a Value {
    let mut tracks = project["tracks"].as_array().unwrap().iter();
    let found = tracks.find_map(|track| {
        let mut items = track["items"].as_array()?.iter();
        items.find(|item| item["id"] == id)
    });
    found.unwrap_or(&Value::Null)
}

fn turn(talk: &mut Talk, prompt: &str) -> Value {
    talk.turn(&json!({ "prompt": prompt, "access": "auto" }), true)
}

fn wait_for_answers(talk: &Talk, count: usize) {
    let start = Instant::now();
    while talk.lines("results.jsonl").len() < count {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "no answer {count}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_copy_is_finished_in_the_turn_that_makes_it_and_in_a_later_one() {
    let mut talk = film(&json!([
        [
            read(),
            make_copy(),
            moved("one", 1500, "Meant for the copy"),
            in_copy(read()),
            in_copy(moved("one", 1500, "Title off the face")),
            in_copy(edit(&[insert_title("two", 60)], "A second title")),
            in_copy(call("render_frames", json!({ "frames": [0] }))),
            in_copy(call("project_check", json!({}))),
            in_copy(call("ui_show", json!({ "frame": 0 }))),
            of("Other", read()),
            of("open", read()),
        ],
        [
            in_copy(read()),
            in_copy(moved("one", 1400, "A little higher")),
            in_copy(call("copy_remove", json!({}))),
            read(),
            moved("one", 200, "In the film itself"),
        ],
    ]));
    let before = read_project(&talk.film);
    let first = turn(&mut talk, "A vertical copy for Reels");

    let answers = talk.answers();
    answers[1].expect_ok();
    answers[2].expect_refused("say which film this changes");
    assert_eq!(answers[3].expect_ok().json()["canvas"]["width"], 1080);
    answers[4].expect_ok();
    answers[5].expect_ok();
    assert_eq!(answers[6].expect_ok().pictures.len(), 1);
    answers[7].expect_ok();
    answers[8].expect_refused("open project alone");
    answers[9].expect_refused("This chat has made \"Film 9x16\"");
    assert_eq!(answers[10].expect_ok().json()["canvas"]["width"], 1920);
    assert_eq!(read_project(&talk.film), before);
    let copy = copy_of(&talk);
    assert_eq!(item(&read_project(&copy), "one")["transform"]["y"], 1500);
    assert_eq!(first["edits"], json!([]));
    let told = &first["copies"];
    assert_eq!(told.as_array().unwrap().len(), 1);
    assert_eq!(told[0]["name"], COPY);
    assert_eq!(told[0]["isNew"], true);
    assert_eq!(told[0]["edits"][0]["summary"], "Title off the face");

    let second = turn(&mut talk, "The title a bit higher");
    let answers = talk.answers().split_off(11);
    answers[1].expect_ok();
    answers[2].expect_refused("only a copy that you made in this turn");
    answers[4].expect_ok();
    assert_eq!(second["copies"][0]["isNew"], false);
    assert_eq!(second["edits"].as_array().unwrap().len(), 1);
    assert_eq!(item(&read_project(&copy), "one")["transform"]["y"], 1400);

    let id = json!({ "turnId": second["id"] });
    talk.client.ok("agent.undoTurn", id);
    assert_eq!(read_project(&talk.film)["tracks"], before["tracks"]);
    assert_eq!(item(&read_project(&copy), "one")["transform"]["y"], 1400);
    talk.client.ok("project.open", json!({ "dir": copy }));
    let undone = talk.client.ok("project.undo", json!({}));
    assert_eq!(item(&undone["project"], "one")["transform"]["y"], 1500);
    let undone = talk.client.ok("project.undo", json!({}));
    assert_eq!(titles(&undone), ["one"], "the turn is one step of undo");
}

#[test]
fn only_a_trial_copy_of_the_turn_is_removed() {
    let remove = || in_copy(call("copy_remove", json!({})));
    let wait = json!({ "await": "<scratch>/next.json" });
    let mut talk = film(&json!([[make_copy(), remove(), make_copy(), wait]]));
    let copy = copy_of(&talk);
    let sent = talk.send("A vertical copy");
    wait_for_answers(&talk, 3);
    talk.answers()[1].expect_ok();
    let folders = std::fs::read_dir(talk.server.work()).unwrap();
    let names = folders.map(|it| it.unwrap().file_name().into_string().unwrap());
    assert_eq!(names.filter(|it| it.starts_with("Film 9x16")).count(), 1);

    let window = Server::start();
    let mut user = window.connect();
    user.ok("project.open", json!({ "dir": copy }));
    user.ok("project.edit", json!({ "ops": [insert_title("mine", 60)] }));
    user.ok("project.close", json!({}));
    talk.play("next.json", &json!([remove()]));
    let turn = talk.over(&sent);
    talk.answers()[3].expect_refused("so it stays");
    assert!(copy.join("project.json").is_file());
    assert_eq!(turn["copies"].as_array().unwrap().len(), 1);
}

/// The titles of a project, as its file has them.
fn titles_in(folder: &Path) -> Vec<String> {
    titles(&json!({ "project": read_project(folder) }))
}

#[test]
fn the_agent_hears_of_what_the_user_did_in_the_copy_between_its_calls() {
    let wait = json!({ "await": "<scratch>/next.json" });
    let mut talk = film(&json!([[make_copy(), in_copy(read()), wait]]));
    let copy = copy_of(&talk);
    let sent = talk.send("A vertical copy");
    wait_for_answers(&talk, 2);
    let window = Server::start();
    let mut user = window.connect();
    user.ok("project.open", json!({ "dir": copy }));
    user.ok("project.edit", json!({ "ops": [insert_title("mine", 60)] }));
    user.ok("project.close", json!({}));
    let late = in_copy(moved("one", 1500, "Title off the face"));
    talk.play("next.json", &json!([late.clone(), in_copy(read()), late]));
    talk.over(&sent);
    let answers = talk.answers();
    answers[2].expect_refused("changed in another window");
    answers[4].expect_ok();
    assert_eq!(titles_in(&copy), ["one", "mine"]);
}

#[test]
fn a_copy_that_is_open_in_a_window_has_one_state_on_both_sides() {
    let title = |id: &str, start| in_copy(edit(&[insert_title(id, start)], id));
    let wait = |name: &str| json!({ "await": format!("<scratch>/{name}.json") });
    let plan = json!([[make_copy(), in_copy(read()), wait("open"), wait("changed")]]);
    let mut talk = film(&plan);
    let copy = copy_of(&talk);
    let sent = talk.send("A vertical copy");

    let window = Server::start();
    let mut user = window.connect();
    wait_for_answers(&talk, 2);
    user.ok("project.open", json!({ "dir": copy }));
    let seen = user.request("project.subscribe", json!({}));
    talk.play("open.json", &json!([title("agents", 60)]));
    user.event_where(seen, |state| titles(state).contains(&"agents".to_string()));
    user.ok(
        "project.edit",
        json!({ "ops": [insert_title("users", 120)] }),
    );
    talk.play(
        "changed.json",
        &json!([title("late", 180), in_copy(read())]),
    );
    talk.over(&sent);

    let answers = talk.answers();
    answers[2].expect_ok();
    let late = answers[3].expect_ok();
    assert!(late.text.contains("userChanges"), "{}", late.text);
    let all = ["one", "agents", "users", "late"];
    assert_eq!(titles_in(&copy), all);
    let shown = user.ok("project.get", json!({}));
    assert_eq!(titles(&shown), all);
    assert_eq!(titles(&user.ok("project.undo", json!({}))), all[..3]);
    assert_eq!(titles_in(&talk.film), ["one"]);
}

#[test]
fn the_server_program_finishes_a_copy_too() {
    let folder = tempfile::tempdir().unwrap();
    let place = folder.path().canonicalize().unwrap();
    let title = in_copy(edit(&[insert_title("one", 0)], "A title"));
    let look = in_copy(call("render_frames", json!({ "frames": [0] })));
    let plan = json!([[make_copy(), in_copy(read()), title, look]]);
    std::fs::write(place.join("plan.json"), plan.to_string()).unwrap();
    let inside = |name: &str| place.join(name).display().to_string();
    let claude = helpers().join("fake-claude.ts").display().to_string();
    let (plan, results) = (inside("plan.json"), inside("results.jsonl"));
    let variables = [
        ("UNCUT_CLAUDE", claude.as_str()),
        ("FAKE_PLAN", &plan),
        ("FAKE_RESULT_LOG", &results),
    ];
    let (_running, mut client) = Running::start(&place, &variables);
    let message = json!({ "prompt": "A vertical copy", "access": "auto" });
    client.ok("agent.send", message);
    let states = client.request("agent.subscribe", json!({}));
    let is_over = |state: &Value| state["turns"][0]["status"] == "done";
    let state = client.event_where(states, is_over);
    let copy = &state["turns"][0]["copies"][0];
    assert_eq!(copy["edits"][0]["summary"], "A title");
    assert_eq!(titles_in(&place.join("Film 9x16.uncut")), ["one"]);
    assert!(titles_in(&place.join("Film.uncut")).is_empty());
    let answers = std::fs::read_to_string(&results).unwrap();
    assert!(answers.lines().last().unwrap().contains("\"image\""));
}

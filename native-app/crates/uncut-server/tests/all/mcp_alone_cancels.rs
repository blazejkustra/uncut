//! `uncut mcp`: calls that end early, what they did until then, and whose they are.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use reqwest::Client;
use serde_json::{Value, json};
use tokio::runtime::Runtime;
use tokio::time::{sleep, timeout};

use super::mcp_alone::{App, SOON, owner, titles_in, wait_until};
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

/// Talks to the app's door itself, as old setups do.
#[derive(Clone)]
struct OverHttp {
    client: Client,
    at: String,
    token: String,
    session: Option<String>,
}

impl OverHttp {
    async fn begin(app: &App) -> Self {
        let mut this = Self {
            client: Client::builder().no_proxy().build().unwrap(),
            at: format!("http://127.0.0.1:{}/mcp", app.gateway.port()),
            token: app.door.token().unwrap(),
            session: None,
        };
        let hello = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {} });
        let answer = this.post(&hello).await;
        let session = answer.headers().get("mcp-session-id");
        this.session = session.map(|session| session.to_str().unwrap().to_string());
        this
    }

    async fn post(&self, message: &Value) -> reqwest::Response {
        let mut asked = self.client.post(&self.at).bearer_auth(&self.token);
        if let Some(session) = &self.session {
            asked = asked.header("mcp-session-id", session);
        }
        asked.body(message.to_string()).send().await.unwrap()
    }

    /// None: it was cancelled.
    async fn call(&self, id: u64, tool: &str, arguments: Value) -> Option<Value> {
        let params = json!({ "name": tool, "arguments": arguments });
        let message =
            json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params });
        let text = self.post(&message).await.text().await.unwrap();
        let answer = serde_json::from_str::<Value>(&text).ok()?;
        Some(answer["result"].clone())
    }

    async fn cancel(&self, id: u64) {
        let params = json!({ "requestId": id });
        let method = "notifications/cancelled";
        self.post(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
            .await;
    }

    async fn title(&self, id: &str) -> Value {
        let read = self.call(1, "project_read", json!({})).await.unwrap();
        let text = read["content"][0]["text"].as_str().unwrap();
        let read: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        let ops = [insert_title(id, 0)];
        let edit = json!({ "baseRevision": read["revision"], "summary": id, "ops": ops });
        self.call(2, "timeline_edit", edit).await.unwrap()
    }
}

#[test]
fn clients_at_the_door_of_the_app_have_calls_and_edits_of_their_own() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = film(&work, "Film");
    let app = App::new(&work);
    app.open(&film);
    Runtime::new().unwrap().block_on(async {
        let [one, other] = [OverHttp::begin(&app).await, OverHttp::begin(&app).await];
        assert!(one.session.is_some() && one.session != other.session);
        let asking = |client: &OverHttp| {
            let client = client.clone();
            tokio::spawn(async move {
                let question = json!({ "question": "Which one?" });
                client.call(7, "ask_user", question).await
            })
        };
        let [of_one, of_other] = [asking(&one), asking(&other)];
        sleep(Duration::from_millis(500)).await;
        other.cancel(7).await;
        let ended = timeout(SOON, of_other).await;
        assert_eq!(ended.expect("it ends").unwrap(), None);
        sleep(Duration::from_millis(200)).await;
        assert!(!of_one.is_finished());
        one.cancel(7).await;
        assert_eq!(timeout(SOON, of_one).await.unwrap().unwrap(), None);

        assert_ne!(one.title("of-one").await["isError"], true);
        let undo = |client: OverHttp| async move {
            let undone = client.call(3, "project_undo", json!({})).await;
            undone.unwrap()["isError"] != true
        };
        let without_session = OverHttp {
            session: None,
            ..other.clone()
        };
        assert!(!undo(other).await);
        assert!(!undo(without_session.clone()).await);
        assert!(undo(one).await);
        without_session.title("of-old-client").await;
        assert!(undo(without_session).await);
    });
    assert!(titles_in(&film).is_empty());
}

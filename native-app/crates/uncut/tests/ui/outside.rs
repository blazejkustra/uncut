//! Agents from outside Uncut, as Claude Code in a terminal: over HTTP to the app.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::real::Place;
use crate::settings::at_page;

const SWITCH: &str = "Let agents outside Uncut work on the open project";

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

struct Agent {
    port: u16,
    token: String,
}

impl Agent {
    /// The status and the body.
    fn send(&self, headers: &[(&str, &str)], body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .unwrap();
        let headers = headers
            .iter()
            .map(|(name, text)| format!("{name}: {text}\r\n"));
        let headers: String = headers.collect();
        let length = body.len();
        write!(
            stream,
            "POST /mcp HTTP/1.1\r\n{headers}content-length: {length}\r\nconnection: close\r\n\r\n{body}"
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
        let body = answer.split_once("\r\n\r\n").unwrap().1;
        (status, body.to_string())
    }

    fn ask(&self, method: &str, params: &Value) -> Value {
        let host = format!("127.0.0.1:{}", self.port);
        let bearer = format!("Bearer {}", self.token);
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let headers = [("host", &*host), ("authorization", &*bearer)];
        let (status, body) = self.send(&headers, &message.to_string());
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }

    /// What the tool says, and whether it failed.
    fn call(&self, tool: &str, arguments: Value) -> (String, bool) {
        let params = json!({ "name": tool, "arguments": arguments });
        let result = self.ask("tools/call", &params)["result"].take();
        let parts = result["content"].as_array().unwrap().iter();
        let texts = parts.filter_map(|part| part["text"].as_str());
        let texts: Vec<_> = texts.collect();
        (texts.join("\n"), result["isError"] == true)
    }
}

fn let_in(app: &mut App, port: u16, data: &Path) -> Agent {
    at_page(app, "Agent");
    let switch = app.find_role("AXCheckBox", SWITCH);
    assert_eq!(switch["value"], "0");
    app.until("in sight", |app| {
        app.scroll(At(500.0, 300.0), -200);
        let at = app.find_role("AXCheckBox", SWITCH);
        (40.0..540.0).contains(&middle(&at).1)
    });
    app.press(SWITCH);
    app.until("open", |app| {
        app.says(&format!("http://127.0.0.1:{port}/mcp"))
    });
    app.picture("outside-settings");
    app.key("escape");
    let token = std::fs::read_to_string(data.join("external-mcp-token")).unwrap();
    Agent {
        port,
        token: token.trim().to_string(),
    }
}

#[test]
fn an_outside_agent_opens_footage_edits_it_and_is_stopped() {
    let place = Place::new();
    let footage = place.path().join("Harbour");
    std::fs::create_dir(&footage).unwrap();
    std::fs::rename(place.clip("shot.mp4", 4), footage.join("shot.mp4")).unwrap();
    let port = free_port();
    let data = place.path().join("app");
    let mut app = App::start_with(
        &["--data", data.to_str().unwrap(), "--size", "1440x900"],
        &[("UNCUT_MCP_PORT", &port.to_string())],
    );
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    let agent = let_in(&mut app, port, &data);

    let host = format!("127.0.0.1:{port}");
    let bearer = format!("Bearer {}", agent.token);
    let right = [("host", &*host), ("authorization", &*bearer)];
    let refused = |headers: &[(&str, &str)]| agent.send(headers, "{}").0;
    assert_eq!(refused(&[("host", "evil.example"), right[1]]), 403);
    assert_eq!(refused(&[right[0], right[1], ("origin", "null")]), 403);
    assert_eq!(refused(&[right[0], ("authorization", "Bearer x")]), 401);
    assert_eq!(agent.send(&right, "[]").0, 400);
    let told = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(agent.send(&right, &told.to_string()).0, 202);

    let hello = agent.ask("initialize", &json!({ "protocolVersion": "2025-06-18" }));
    assert_eq!(hello["result"]["serverInfo"]["name"], "uncut");
    let listed = agent.ask("tools/list", &json!({}))["result"]["tools"].take();
    let names: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|it| &it["name"])
        .collect();
    assert!(names.contains(&&json!("timeline_edit")) && names.contains(&&json!("project_open")));
    let (said, has_failed) = agent.call("project_read", json!({}));
    assert!(
        has_failed && said.starts_with("No project is open in Uncut."),
        "{said}"
    );

    let (said, has_failed) = agent.call("project_open", json!({ "path": footage }));
    assert!(!has_failed && said.contains("Harbour.uncut"), "{said}");
    let said_of_harbour = said;
    app.until("open", |app| app.state()["project"]["name"] == "Harbour");
    app.until("imported", |app| app.says("shot"));
    let (read, _) = agent.call("project_read", json!({}));
    let project: Value = serde_json::from_str(read.lines().next().unwrap()).unwrap();
    let ops = json!([{ "op": "insert_item", "track": "text", "item": {
        "id": "boats", "type": "text", "start": 0, "duration": 30, "text": "Boats",
        "style": { "preset": "text.title" },
    } }]);
    let edit =
        json!({ "baseRevision": project["revision"], "summary": "Named the boats", "ops": ops });
    let (said, has_failed) = agent.call("timeline_edit", edit);
    assert!(!has_failed, "{said}");
    app.press("Agent, Editor");
    app.press("Outside agent");
    app.picture("outside-chat");
    app.until("in the chat", |app| {
        app.says("An outside agent is working over MCP")
    });
    app.picture("outside-chat");
    app.press("Stop the agent");
    app.until("stopped", |app| app.find("Stop the agent").is_none());
    app.picture("outside-stopped");
    let (said, has_failed) = agent.call("project_read", json!({}));
    assert!(
        has_failed && said.starts_with("The user pressed Stop in Uncut."),
        "{said}"
    );

    let film = place.film();
    let (said, has_failed) = agent.call("project_open", json!({ "path": film }));
    assert!(!has_failed, "{said}");
    assert_eq!(said, format!("Project opened at {}.", film.display()));
    assert_eq!(app.tell(json!({ "do": "windows" })), 2);

    let read_in = |folder: &Path| {
        let meta = json!({ "uncut/project": folder });
        let params = json!({ "name": "project_read", "arguments": {}, "_meta": meta });
        agent.ask("tools/call", &params)
    };
    let project_in = |answer: Value| {
        let text = answer["result"]["content"][0]["text"].as_str();
        let project = text.unwrap().lines().next().unwrap();
        serde_json::from_str::<Value>(project).unwrap()["name"].take()
    };
    assert_eq!(project_in(read_in(&film)), "Film");
    let made = said_of_harbour.split(" at ").nth(1).unwrap();
    let harbour = made.lines().next().unwrap().trim_end_matches('.');
    assert_eq!(project_in(read_in(Path::new(harbour))), "Harbour");
    let nowhere = read_in(&place.path().join("Nowhere.uncut"));
    assert_eq!(nowhere["error"]["code"], -32001, "{nowhere}");
}

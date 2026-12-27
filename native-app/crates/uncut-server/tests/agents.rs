//! What the agents do that the TypeScript app didn't, with its fake Claude Code. The rest of their
//! behaviour is compared with that app by `judge/ts/agent-check.ts`.

mod support;

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use support::{Connection, Server, insert_title, read_project};
use uncut_protocol::agent::{AgentFocus, DEFAULT_AGENT, NewAgent};
use uncut_protocol::{AgentCreate, Answer, Refusal, call};
use uncut_store::history::{AgentChange, AgentField, History};

const PATIENCE: Duration = Duration::from_secs(15);

fn helpers() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/helpers")
}

/// A film with the first agent, whose turns the fake plays from a plan.
struct Talk {
    server: Server,
    client: Connection,
    states: u64,
    film: PathBuf,
}

impl Talk {
    fn new(plan: &Value, variables: &[(&str, &str)]) -> Self {
        let server = Server::start_with(|folder, mut options| {
            fs::write(folder.join("plan.json"), plan.to_string()).unwrap();
            let claude = helpers().join("fake-claude.ts");
            let given = &mut options.agent_variables;
            given.set("UNCUT_CLAUDE", claude);
            given.set("FAKE_PLAN", folder.join("plan.json"));
            given.set("FAKE_PROMPT_LOG", folder.join("prompts.jsonl"));
            variables
                .iter()
                .for_each(|(name, value)| given.set(name, value));
            options
        });
        let mut client = server.connect();
        let film = server.film(&mut client);
        let states = client.request("agent.subscribe", json!({}));
        let mut talk = Self {
            server,
            client,
            states,
            film,
        };
        talk.state(|state| state["agents"][0]["status"] == "idle");
        talk
    }

    fn state(&mut self, is_wanted: impl Fn(&Value) -> bool) -> Value {
        self.client.event_where(self.states, is_wanted)
    }

    fn send(&mut self, prompt: &str) -> String {
        let sent = self.client.ok("agent.send", json!({ "prompt": prompt }));
        sent["turnId"].as_str().expect("a turn").to_string()
    }

    fn queue(&mut self, prompt: &str) -> Value {
        self.client
            .ok("agent.send", json!({ "prompt": prompt, "queue": true }))
    }

    fn over(&mut self, turn: &str) -> Value {
        let state =
            self.state(|state| turn_of(state, turn).is_some_and(|it| it["status"] != "running"));
        turn_of(&state, turn).unwrap().clone()
    }

    fn lines(&self, name: &str) -> Vec<Value> {
        let text = fs::read_to_string(self.server.folder.path().join(name)).unwrap_or_default();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn prompts(&self) -> Vec<Value> {
        self.lines("prompts.jsonl")
    }

    /// Opens the film again with this in what it keeps of its first agent.
    fn reopen_with(&mut self, field: AgentField, value: &str) {
        self.client.ok("project.close", json!({}));
        let mut history = History::open(&self.film);
        history
            .save_agent(&AgentChange {
                fields: vec![(field, Some(value.to_string()))],
                ..AgentChange::new(DEFAULT_AGENT)
            })
            .unwrap();
        drop(history);
        let folder = self.film.display().to_string();
        self.client.ok("project.open", json!({ "dir": folder }));
    }
}

fn turn_of<'a>(state: &'a Value, id: &str) -> Option<&'a Value> {
    state["turns"]
        .as_array()?
        .iter()
        .find(|turn| turn["id"] == id)
}

fn edit(ops: &[Value], summary: &str) -> Value {
    json!({ "tool": "timeline_edit", "args": { "baseRevision": "$rev", "summary": summary, "ops": ops } })
}

fn read() -> Value {
    json!({ "tool": "project_read", "args": {} })
}

/// Two tools of Claude Code that ask at the same moment.
fn asks(id: &str, command: &str) -> Value {
    json!({ "raw": { "type": "control_request", "request_id": id, "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "input": { "command": command },
        "tool_use_id": id,
    } } })
}

fn is_running(pid: u64) -> bool {
    let answer = Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output();
    let state = String::from_utf8(answer.unwrap().stdout).unwrap();
    !state.trim().is_empty() && !state.starts_with('Z')
}

fn wait_until(what: &str, is_true: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_true() {
        assert!(start.elapsed() < PATIENCE, "waited in vain: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_message_edits_the_project_and_its_undo_takes_everything_back() {
    let first = [read(), edit(&[insert_title("one", 0)], "One"), edit_two()];
    let mut talk = Talk::new(&json!([first]), &[]);
    let before = read_project(&talk.film);
    let turn = talk.send("Add two titles");
    let done = talk.over(&turn);
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["edits"].as_array().unwrap().len(), 2);
    let saved = read_project(&talk.film).to_string();
    assert!(
        saved.contains("\"one\"") && saved.contains("\"two\""),
        "{saved}"
    );
    let undone = talk.client.ok("agent.undoTurn", json!({ "turnId": turn }));
    assert_eq!(undone["project"], before);
    assert_eq!(read_project(&talk.film), before);
    let state = talk.state(|state| state["turns"][0]["undo"]["state"] == "undone");
    assert_eq!(state["turns"][0]["undo"]["redo"], "available");
    talk.client.ok("agent.redoTurn", json!({ "turnId": turn }));
    assert_eq!(read_project(&talk.film).to_string(), saved);
}

/// Its base is the revision that the edit before it made.
fn edit_two() -> Value {
    json!({ "tool": "timeline_edit", "args": {
        "baseRevision": 1, "summary": "Two", "ops": [insert_title("two", 60)],
    } })
}

#[test]
fn a_turn_that_a_later_edit_builds_on_is_undone_as_a_whole_or_not_at_all() {
    let first = [read(), edit(&[insert_title("one", 0)], "One"), edit_two()];
    let mut talk = Talk::new(&json!([first]), &[]);
    let turn = talk.send("Add two titles");
    talk.over(&turn);
    let change = json!({ "op": "update_item", "item": "two", "set": { "text": "By hand" } });
    talk.client.ok("project.edit", json!({ "ops": [change] }));
    let before = read_project(&talk.film);
    let refused = talk
        .client
        .error("agent.undoTurn", json!({ "turnId": turn }));
    assert!(
        !refused["message"].as_str().unwrap().is_empty(),
        "{refused}"
    );
    assert_eq!(read_project(&talk.film), before);
    let state = talk.state(|state| state["turns"][0]["undo"]["state"] == "blocked");
    assert!(state["turns"][0]["undo"]["reason"].is_string());
    talk.client.ok("project.undo", json!({}));
    let undone = talk.client.ok("agent.undoTurn", json!({ "turnId": turn }));
    assert!(!undone["project"].to_string().contains("\"two\""));
}

#[test]
fn cards_wait_behind_each_other_and_each_gets_its_own_answer() {
    let both = [
        asks("a", "npm install one"),
        asks("b", "npm install two"),
        json!({ "sleep": 600_000 }),
    ];
    let mut talk = Talk::new(&json!([both]), &[]);
    let turn = talk.send("Install both");
    let state = talk.state(|state| {
        state["agents"][0]["approvals"]
            .as_array()
            .is_some_and(|it| it.len() == 1)
    });
    let agent = &state["agents"][0];
    let (first, second) = (&agent["approval"], &agent["approvals"][0]);
    assert_eq!(first["permission"]["target"], "npm install one");
    assert_eq!(second["permission"]["target"], "npm install two");
    let answered = talk.client.ok(
        "agent.approve",
        json!({ "id": second["id"], "allow": true }),
    );
    assert_eq!(answered, json!({ "accepted": true }));
    let state = talk.state(|state| state["agents"][0].get("approvals").is_none());
    assert_eq!(state["agents"][0]["approval"]["id"], first["id"]);
    talk.client.ok(
        "agent.approve",
        json!({ "id": first["id"], "allow": false }),
    );
    let again = talk
        .client
        .ok("agent.approve", json!({ "id": first["id"], "allow": true }));
    assert_eq!(again, json!({ "accepted": false }));
    talk.client.ok("agent.cancel", json!({}));
    assert_eq!(talk.over(&turn)["status"], "cancelled");
}

#[test]
fn a_waiting_message_is_kept_with_the_project_and_sent_when_the_turn_ends() {
    let plan = json!([[{ "text": "Busy" }, { "sleep": 600_000 }], [{ "text": "Second." }]]);
    let mut talk = Talk::new(&plan, &[]);
    let first = talk.send("Work long");
    talk.state(|state| state["turns"][0]["items"][0]["text"] == "Busy");
    let sent = talk.queue("Not this");
    assert_eq!(sent, json!({}));
    talk.queue("");
    let state = talk.state(|state| {
        state["agents"][0]["status"] == "working" && state["agents"][0].get("queued").is_none()
    });
    assert_eq!(state["turns"].as_array().unwrap().len(), 1);
    talk.queue("Then this");
    talk.state(|state| state["agents"][0]["queued"]["prompt"] == "Then this");
    let folder = talk.film.display().to_string();
    talk.client.ok("project.close", json!({}));
    talk.client.ok("project.open", json!({ "dir": folder }));
    let state = talk.state(|state| {
        state["agents"][0]["queued"]["prompt"] == "Then this"
            && state["agents"][0]["status"] == "idle"
    });
    assert_ne!(turn_of(&state, &first).unwrap()["status"], "running");
    let second = talk.send("Then this");
    let state =
        talk.state(|state| turn_of(state, &second).is_some_and(|turn| turn["status"] != "running"));
    let done = turn_of(&state, &second).unwrap();
    assert_eq!(done["items"][0]["text"], "Second.");
    assert_eq!(state["agents"][0].get("queued"), None);
    assert_eq!(state["turns"].as_array().unwrap().len(), 2);
}

/// A project can come from anyone, with anything where the id of a conversation belongs.
#[test]
fn a_saved_conversation_that_is_no_id_starts_a_new_one() {
    let ids = [
        "--settings=/tmp/x.json",
        "-c",
        "../../elsewhere",
        "codex:--x",
        "a b",
    ];
    let plan: Vec<_> = ids.iter().map(|_| json!([{ "text": "Hello." }])).collect();
    let mut talk = Talk::new(&json!(plan), &[]);
    for (count, id) in ids.into_iter().enumerate() {
        talk.reopen_with(AgentField::SessionId, id);
        let state = talk.state(|state| state["agents"][0]["warning"].is_string());
        let warning = state["agents"][0]["warning"].as_str().unwrap();
        assert!(warning.contains("starts a new one"), "{warning}");
        let turn = talk.send("Hello");
        assert_eq!(talk.over(&turn)["status"], "done", "{id}");
        let prompts = talk.prompts();
        assert_eq!(prompts.len(), count + 1);
        assert_eq!(prompts[count]["resume"], Value::Null, "{id}");
    }
    talk.reopen_with(AgentField::SessionId, "an-id_1");
    let state = talk.state(|state| state["agents"][0]["status"] == "idle");
    assert_eq!(state["agents"][0].get("warning"), None);
    let turn = talk.send("Hello");
    talk.over(&turn);
    assert_eq!(talk.prompts().last().unwrap()["resume"], "an-id_1");
}

#[test]
fn a_waiting_message_that_came_with_the_project_waits_for_the_user() {
    let mut talk = Talk::new(&json!([[{ "text": "One." }], [{ "text": "Two." }]]), &[]);
    let saved = json!({ "prompt": "From the project", "access": "auto" });
    talk.reopen_with(AgentField::Queued, &saved.to_string());
    let state = talk.state(|state| state["agents"][0]["queued"].is_object());
    let queued = &state["agents"][0]["queued"];
    assert_eq!(queued["prompt"], "From the project");
    assert!(
        queued["problem"].is_string() && queued.get("access").is_none(),
        "{queued}"
    );

    let is_over = |state: &Value, turn: &str| {
        let is_done = turn_of(state, turn).is_some_and(|it| it["status"] == "done");
        is_done && state["agents"][0]["status"] == "idle"
    };
    let mine = talk.send("Mine");
    let state = talk.state(|state| is_over(state, &mine));
    assert_eq!(state["agents"][0]["queued"]["prompt"], "From the project");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(talk.prompts().len(), 1);

    let turn = talk.send("From the project");
    let state = talk.state(|state| is_over(state, &turn));
    assert!(state["agents"][0].get("queued").is_none(), "{state}");
    assert_eq!(state["turns"].as_array().unwrap().len(), 2);
}

/// The fake Codex, whose questions name another folder than the project's.
fn codex_elsewhere(folder: &Path) -> PathBuf {
    let program = folder.join("codex");
    let script = format!(
        r##"#!/bin/sh
'{}' "$@" | perl -pe 'BEGIN {{ $| = 1 }} s#"cwd":"[^"]*"#"cwd":"/usr/share"# if /requestApproval/'
"##,
        helpers().join("fake-codex.ts").display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    program
}

/// Codex trusts the folder of a conversation that may write, and then starts what the project's own
/// settings name.
#[test]
fn codex_is_told_never_to_trust_a_project() {
    let around = tempfile::tempdir().unwrap();
    let program = around.path().join("codex");
    let given = around.path().join("given");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nexec '{}' \"$@\"\n",
        given.display(),
        helpers().join("fake-codex.ts").display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let program = program.display().to_string();
    let mut talk = Talk::new(&json!([[{ "text": "Hi" }]]), &[("UNCUT_CODEX", &program)]);
    for access in ["look", "ask", "auto"] {
        let message = json!({ "prompt": "Look", "provider": "codex", "access": access });
        let turn = talk.client.ok("agent.send", message)["turnId"].clone();
        assert_eq!(talk.over(turn.as_str().unwrap())["status"], "done");
        let given = fs::read_to_string(&given).unwrap();
        let lines: Vec<_> = given.lines().collect();
        let [server, option, trust] = lines[..] else {
            panic!("{given}");
        };
        assert_eq!([server, option], ["app-server", "-c"]);
        for folder in [talk.film.as_path(), &talk.server.work(), Path::new("/")] {
            let untrusted = format!(
                "{:?}={{trust_level=\"untrusted\"}}",
                folder.display().to_string()
            );
            assert!(trust.contains(&untrusted), "{access}: {trust}");
        }
    }
}

#[test]
fn a_command_of_codex_is_judged_in_the_folder_it_runs_in() {
    let around = tempfile::tempdir().unwrap();
    let elsewhere = codex_elsewhere(around.path()).display().to_string();
    let here = helpers().join("fake-codex.ts").display().to_string();
    let plan = json!([[{ "command": "ls", "approval": true }]]);
    let message = json!({ "prompt": "Look", "provider": "codex", "access": "auto" });

    let mut talk = Talk::new(&plan, &[("UNCUT_CODEX", &here)]);
    let turn = talk.client.ok("agent.send", message.clone())["turnId"].clone();
    assert_eq!(talk.over(turn.as_str().unwrap())["status"], "done");
    assert_eq!(talk.prompts()[0]["approvals"][0]["decision"], "accept");

    let mut talk = Talk::new(&plan, &[("UNCUT_CODEX", &elsewhere)]);
    let turn = talk.client.ok("agent.send", message)["turnId"].clone();
    let state = talk.state(|state| state["agents"][0]["approval"].is_object());
    let card = &state["agents"][0]["approval"];
    let asked = &card["permission"];
    assert_eq!(asked["target"], "ls");
    assert_eq!(asked["always"], false);
    assert!(
        asked["why"].as_str().unwrap().contains("/usr/share"),
        "{asked}"
    );
    let answer = json!({ "id": card["id"], "allow": false });
    talk.client.ok("agent.approve", answer);
    talk.over(turn.as_str().unwrap());
    assert_eq!(talk.prompts()[0]["approvals"][0]["decision"], "decline");
}

#[test]
fn what_was_asked_before_uncut_quits_is_saved() {
    let server = Server::start();
    let film = server.film(&mut server.connect());
    let client = server.service.client();
    let names = ["Ada", "Bo", "Cy", "Di", "Ed"];
    let made = names.map(|name| {
        let new = NewAgent {
            name: Some(name.to_string()),
            focus: AgentFocus::default(),
        };
        call::<AgentCreate>(&client, new)
    });
    let Server {
        folder,
        listening,
        service,
    } = server;
    drop((client, listening, service));

    let again = support::service(folder.path());
    for made in made {
        assert!(wait_for(made).is_ok());
    }
    let listening = again.listen(support::access()).unwrap();
    let mut client = Connection::to(listening.address(), support::TOKEN);
    client.ok("project.open", json!({ "dir": film }));
    let states = client.request("agent.subscribe", json!({}));
    let state = client.event_where(states, |state| state["agents"].is_array());
    let agents = state["agents"].as_array().unwrap().iter();
    let kept: Vec<_> = agents.skip(1).map(|agent| agent["name"].clone()).collect();
    assert_eq!(kept, names);
}

fn wait_for<T>(answer: Answer<T>) -> Result<T, Refusal> {
    let runtime = tokio::runtime::Builder::new_current_thread().build();
    runtime.unwrap().block_on(answer)
}

#[test]
fn a_waiting_message_goes_out_after_the_turn() {
    let plan = json!([[{ "sleep": 300 }, { "text": "First." }], [{ "text": "Second." }]]);
    let mut talk = Talk::new(&plan, &[]);
    talk.send("One");
    talk.queue("Two");
    let state = talk.state(|state| state["turns"][1]["status"] == "done");
    assert_eq!(state["turns"][1]["prompt"], "Two");
    assert_eq!(state["agents"][0].get("queued"), None);
}

/// Names only: what a variable says is never looked at.
#[test]
fn an_agent_gets_its_own_sign_in_and_no_other_key() {
    let sign_in = [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "ANTHROPIC_CUSTOM_HEADERS",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_CLIENT_CERT",
        "CLAUDE_CODE_CLIENT_KEY",
        "CLAUDE_CODE_USE_BEDROCK",
        "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY",
        "AWS_SESSION_TOKEN",
        "AWS_BEARER_TOKEN_BEDROCK",
        "AWS_PROFILE",
        "AWS_REGION",
    ];
    let others = [
        "OPENAI_API_KEY",
        "GEMINI_API_KEY",
        "ELEVENLABS_API_KEY",
        "GITHUB_TOKEN",
        "MY_COMPANY_SECRET",
        "DATABASE_PASSWORD",
        "AZURE_CLIENT_ID",
        "GOOGLE_APPLICATION_CREDENTIALS",
    ];
    let all: Vec<_> = sign_in
        .iter()
        .chain(&others)
        .map(|name| (*name, "1"))
        .collect();
    let mut talk = Talk::new(&json!([[{ "text": "Hello." }]]), &all);
    let turn = talk.send("Hello");
    talk.over(&turn);
    let prompts = talk.prompts();
    let names = prompts[0]["env"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap());
    let names: BTreeSet<_> = names.collect();
    let missing: Vec<_> = sign_in
        .iter()
        .filter(|name| !names.contains(*name))
        .collect();
    let leaked: Vec<_> = others.iter().filter(|name| names.contains(*name)).collect();
    assert!(
        missing.is_empty(),
        "the agent can't sign in with {missing:?}"
    );
    assert!(leaked.is_empty(), "the agent has {leaked:?}");
}

#[test]
fn a_claude_code_that_never_answers_ends_the_turn() {
    let quiet = [("FAKE_IGNORE_INIT", "1"), ("UNCUT_AGENT_INIT_MS", "400")];
    let mut talk = Talk::new(&json!([[{ "text": "Never." }]]), &quiet);
    let turn = talk.send("Hello");
    let ended = talk.over(&turn);
    assert_eq!(ended["status"], "error");
    assert!(
        ended["error"].as_str().unwrap().contains("didn't"),
        "{ended}"
    );
}

#[test]
fn stop_ends_a_program_that_doesnt_listen() {
    let deaf = [
        ("FAKE_IGNORE_INTERRUPT", "1"),
        ("UNCUT_AGENT_INTERRUPT_MS", "300"),
    ];
    let mut talk = Talk::new(&json!([[{ "text": "Busy" }, { "sleep": 600_000 }]]), &deaf);
    let turn = talk.send("Work long");
    talk.state(|state| state["turns"][0]["items"][0]["text"] == "Busy");
    talk.client.ok("agent.cancel", json!({}));
    assert_eq!(talk.over(&turn)["status"], "cancelled");
    let pid = talk.prompts()[0]["pid"].as_u64().unwrap();
    wait_until("the end of the program", || !is_running(pid));
}

#[test]
fn a_quiet_session_closes_and_its_conversation_goes_on() {
    let plan = json!([[{ "text": "One." }], [{ "text": "Two." }]]);
    let mut talk = Talk::new(&plan, &[("UNCUT_AGENT_IDLE_MS", "300")]);
    let first = talk.send("One");
    talk.over(&first);
    let pid = talk.prompts()[0]["pid"].as_u64().unwrap();
    wait_until("the end of the quiet program", || !is_running(pid));
    let second = talk.send("Two");
    talk.over(&second);
    let prompts = talk.prompts();
    assert_ne!(prompts[1]["pid"], prompts[0]["pid"]);
    assert_eq!(prompts[1]["resume"], "fake-session");
}

#[test]
fn an_edit_from_a_turn_that_was_stopped_changes_nothing() {
    let mut talk = Talk::new(&json!([[{ "text": "Busy" }, { "sleep": 600_000 }]]), &[]);
    let turn = talk.send("Work long");
    talk.state(|state| state["turns"][0]["items"][0]["text"] == "Busy");
    let token = talk.prompts()[0]["mcpToken"].as_str().unwrap().to_string();
    let socket = socket_of(&talk);
    talk.client.ok("agent.cancel", json!({}));
    talk.over(&turn);
    let before = read_project(&talk.film);
    let answer = call_tool(
        &socket,
        &token,
        &edit(&[insert_title("late", 0)], "Late")["args"],
    );
    assert_eq!(answer["result"]["isError"], true, "{answer}");
    let wrong = call_tool(&socket, "another-token", &json!({}));
    assert_eq!(wrong, Value::Null);
    assert_eq!(read_project(&talk.film), before);
}

fn socket_of(talk: &Talk) -> PathBuf {
    let prompts = talk.prompts();
    let arguments = prompts[0]["argv"].as_array().unwrap();
    let at = arguments
        .iter()
        .position(|it| it == "--mcp-config")
        .unwrap();
    let servers = fs::read_to_string(arguments[at + 1].as_str().unwrap()).unwrap();
    let servers: Value = serde_json::from_str(&servers).unwrap();
    let socket = &servers["mcpServers"]["uncut"]["env"]["UNCUT_AGENT_SOCKET"];
    socket.as_str().unwrap().into()
}

/// Calls `timeline_edit` the way an agent's own bridge does. Null when the socket closes on it.
fn call_tool(socket: &Path, token: &str, arguments: &Value) -> Value {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    let mut stream = UnixStream::connect(socket).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let call = json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {
        "name": "timeline_edit", "arguments": arguments,
    } });
    write!(stream, "{token}\n{call}\n").unwrap();
    let lines = BufReader::new(stream).lines().map_while(Result::ok);
    let answers = lines.filter_map(|line| serde_json::from_str::<Value>(&line).ok());
    answers
        .into_iter()
        .find(|it| it["id"] == 7)
        .unwrap_or_default()
}

/// Whole conversations against the recording of the TypeScript server.
#[test]
fn conversations_agree_with_the_typescript_app() {
    let judge = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../judge/ts/agent-check.ts");
    let mut node = Command::new("node");
    node.arg(judge)
        .args(["--native", env!("CARGO_BIN_EXE_uncut-server")]);
    let answer = node.output().unwrap();
    let said = String::from_utf8_lossy(&answer.stdout);
    let errors = String::from_utf8_lossy(&answer.stderr);
    assert!(answer.status.success(), "{said}{errors}");
}

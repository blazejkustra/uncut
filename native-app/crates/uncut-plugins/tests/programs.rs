//! The programs of plugins: how they start, answer, misbehave and end.

mod support;

use std::fs;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use support::{
    Home, allow, call, call_own, is_alive, is_gone, tool, until, write_manifest, write_program,
};
use tokio_util::sync::CancellationToken;
use uncut_plugins::{Call, Content, Plugins, Starter, write_starter};
use uncut_protocol::InstallPlugin;

const FAKE: &str = "fake.capture";
/// The role of this test program when it plays an Uncut that is killed.
const VICTIM: &str = "UNCUT_TEST_VICTIM";

async fn allowed(home: &Home, changes: Value) -> Arc<Plugins> {
    home.fake("dev/fake", changes);
    let plugins = home.plugins();
    allow(&plugins, FAKE).await;
    plugins
}

fn with_tools(names: &[&str]) -> Value {
    json!({ "agentTools": names.iter().map(|name| tool(name)).collect::<Vec<_>>() })
}

fn started(home: &Home) -> Vec<i64> {
    let logged = home.logged();
    logged
        .iter()
        .filter_map(|line| line["pid"].as_i64())
        .collect()
}

#[tokio::test]
async fn a_program_starts_at_its_first_call_and_stays() {
    let home = Home::new();
    let plugins = allowed(&home, json!({})).await;
    plugins.list().await;
    assert!(
        plugins.host().running().is_empty(),
        "looking at plugins starts none"
    );
    assert!(home.logged().is_empty());
    let answer = call(&plugins, "fake_echo", json!({ "text": "żółć 👋" })).await;
    assert_eq!(answer.said(), "fake_echo: żółć 👋");
    assert!(
        matches!(&answer.content[1], Content::Picture { kind, data } if *kind == "image/png" && data.starts_with("iVBOR"))
    );
    let both = tokio::join!(
        call(&plugins, "fake_env", json!({})),
        call(&plugins, "fake_env", json!({}))
    );
    assert_eq!(both.0.said(), both.1.said());
    let facts: Value = serde_json::from_str(&both.0.said()).unwrap();
    assert_eq!(
        facts["cwd"],
        home.root.join("dev/fake").display().to_string()
    );
    assert_eq!(facts["argv"], json!(["--from-manifest"]));
    assert_eq!(started(&home).len(), 1);
    let process = started(&home)[0];
    plugins.stop().await;
    assert!(is_gone(process).await);
}

#[tokio::test]
async fn first_calls_at_once_share_one_start() {
    let home = Home::new();
    let plugins = allowed(&home, json!({})).await;
    let calls = (0..8).map(|_| {
        let plugins = Arc::clone(&plugins);
        tokio::spawn(async move { call(&plugins, "fake_echo", json!({ "text": "x" })).await })
    });
    for call in calls.collect::<Vec<_>>() {
        assert_eq!(call.await.unwrap().said(), "fake_echo: x");
    }
    assert_eq!(started(&home).len(), 1);
    plugins.stop().await;
}

/// Names only: no value of a variable is read here.
#[tokio::test]
async fn a_program_gets_the_variables_it_is_given_and_no_others() {
    let home = Home::new();
    let plugins = allowed(&home, json!({})).await;
    call(&plugins, "fake_env", json!({})).await;
    let logged = home.logged();
    let names: Vec<_> = logged[0]["env"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let own: Vec<_> = names
        .iter()
        .filter(|name| {
            ![
                "FAKE_PLUGIN_LOG",
                "HOME",
                "PATH",
                "TMPDIR",
                "__CF_USER_TEXT_ENCODING",
            ]
            .contains(name)
        })
        .collect();
    assert!(own.is_empty(), "also {own:?}");
    plugins.stop().await;
}

#[tokio::test]
async fn a_crash_is_told_and_the_next_call_starts_it_again() {
    let home = Home::new();
    let plugins = allowed(&home, json!({})).await;
    let crashed = call(&plugins, "fake_crash", json!({})).await;
    assert!(crashed.is_error);
    assert!(
        crashed.said().contains("It starts again on the next call"),
        "{}",
        crashed.said()
    );
    assert_eq!(
        call(&plugins, "fake_echo", json!({ "text": "again" }))
            .await
            .said(),
        "fake_echo: again"
    );
    let started = started(&home);
    assert_eq!(started.len(), 2);
    assert_ne!(started[0], started[1]);
    plugins.stop().await;
}

#[tokio::test]
async fn one_that_keeps_crashing_is_left_alone_for_a_while() {
    let home = Home::new();
    let plugins = allowed(&home, json!({})).await;
    let begin = Instant::now();
    for _ in 0..5 {
        call(&plugins, "fake_crash", json!({})).await;
    }
    assert!(
        begin.elapsed() > Duration::from_millis(250 + 500 + 1000),
        "each start waits longer"
    );
    let refused = call(&plugins, "fake_echo", json!({})).await;
    assert!(
        refused
            .said()
            .contains("stopped unexpectedly 5 times in the last minute"),
        "{}",
        refused.said()
    );
    assert_eq!(started(&home).len(), 5);
}

#[tokio::test]
async fn a_tool_that_takes_too_long_is_stopped() {
    let home = Home::new();
    let runtime =
        json!({ "type": "process", "command": "node", "args": ["server.ts"], "timeoutSeconds": 1 });
    let plugins = allowed(&home, json!({ "runtime": runtime })).await;
    let begin = Instant::now();
    let late = call(&plugins, "fake_sleep", json!({ "ms": 60000 })).await;
    assert!(
        late.is_error && late.said().contains("Uncut stopped it"),
        "{}",
        late.said()
    );
    assert!(begin.elapsed() < Duration::from_secs(15));
    assert!(is_gone(started(&home)[0]).await);
}

#[tokio::test]
async fn a_cancelled_call_is_told_to_the_program() {
    let home = Home::new();
    let plugins = allowed(&home, json!({})).await;
    call(&plugins, "fake_echo", json!({})).await;
    let cancel = CancellationToken::new();
    let sleeping = Call {
        tool: "fake_sleep".into(),
        arguments: json!({ "ms": 60000 }),
        cancel: cancel.clone(),
        ..Call::default()
    };
    let (answer, ()) = tokio::join!(call_own(&plugins, FAKE, sleeping), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        cancel.cancel();
    });
    assert!(answer.is_error);
    assert!(
        until(|| home
            .logged()
            .iter()
            .any(|line| line.get("cancelled").is_some()))
        .await
    );
    assert!(is_alive(started(&home)[0]), "others may still use it");
    plugins.stop().await;
}

#[tokio::test]
async fn what_a_program_leaves_behind_ends_with_it() {
    let home = Home::new();
    let plugins = allowed(&home, with_tools(&["fake_orphan"])).await;
    let answer = call(&plugins, "fake_orphan", json!({})).await;
    let said: Value = serde_json::from_str(&answer.said()).unwrap();
    let child = said["child"].as_i64().unwrap();
    assert!(is_gone(started(&home)[0]).await);
    assert!(
        is_gone(child).await,
        "the sleep that the plugin started still runs"
    );
}

#[tokio::test]
async fn a_child_that_does_not_want_to_end_ends_with_the_program() {
    let home = Home::new();
    let plugins = stubborn(&home).await;
    call(&plugins, "stubborn_start", json!({})).await;
    assert!(until(|| !started(&home).is_empty()).await);
    let child = started(&home)[0];
    assert!(is_alive(child));
    plugins.stop().await;
    assert!(is_gone(child).await);
}

#[tokio::test]
async fn lines_that_make_no_sense_are_passed_over() {
    let home = Home::new();
    let plugins = allowed(&home, with_tools(&["fake_junk"])).await;
    assert_eq!(
        call(&plugins, "fake_junk", json!({})).await.said(),
        "still here"
    );
    let logged = home.logged();
    let reply = |id: &str| {
        logged
            .iter()
            .find(|line| line["reply"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(reply("p1")["result"], json!({}));
    assert_eq!(reply("s1")["error"]["code"], -32601);
    plugins.stop().await;
}

#[tokio::test]
async fn a_line_without_an_end_stops_the_program() {
    let home = Home::new();
    let plugins = allowed(&home, with_tools(&["fake_flood"])).await;
    let answer = call(&plugins, "fake_flood", json!({})).await;
    assert!(answer.is_error, "{}", answer.said());
    assert!(
        answer.said().contains("more than 16 MB in one message"),
        "{}",
        answer.said()
    );
    assert!(is_gone(started(&home)[0]).await);
}

#[tokio::test]
async fn only_pictures_the_agent_can_see_are_passed_on() {
    let home = Home::new();
    let plugins = allowed(&home, with_tools(&["fake_images"])).await;
    let answer = call(&plugins, "fake_images", json!({})).await;
    let pictures = answer
        .content
        .iter()
        .filter(|content| matches!(content, Content::Picture { .. }));
    assert_eq!(
        pictures.count(),
        1,
        "the GIF: the SVG and the one of 6 MB aren't pictures it takes"
    );
    plugins.stop().await;
}

const SHELL_PLUGIN: &str = r#"#!/bin/sh
while read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{\"tools\":{}},\"serverInfo\":{\"name\":\"shell\",\"version\":\"1\"}}}" ;;
    *'"tools/call"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"hello from sh\"}]}}" ;;
  esac
done
"#;

/// Its child hears neither the end of its input nor a polite request to end.
const STUBBORN_CHILD: &str = r#"*'"tools/call"'*) sh -c 'trap "" TERM; echo "{\"pid\":$$}" >> "$FAKE_PLUGIN_LOG"; exec sleep 60' < /dev/null > /dev/null 2>&1 &
      echo "#;

async fn stubborn(home: &Home) -> Arc<Plugins> {
    let folder = home.root.join("dev/stubborn");
    let changes = json!({
        "id": "stubborn.plugin", "runtime": { "type": "process", "command": "./run.sh" },
        "agentTools": [tool("stubborn_start")],
    });
    write_manifest(
        &folder,
        &support::changed(support::fake_manifest(), changes),
    );
    let program = SHELL_PLUGIN.replace(r#"*'"tools/call"'*) echo "#, STUBBORN_CHILD);
    write_program(&folder.join("run.sh"), &program);
    let plugins = home.plugins();
    allow(&plugins, "stubborn.plugin").await;
    plugins
}

/// The protocol asks for no language: this one needs no Node.
#[tokio::test]
async fn a_plugin_may_be_written_in_anything() {
    let home = Home::new();
    let folder = home.root.join("dev/shell");
    let changes = json!({
        "id": "shell.plugin", "runtime": { "type": "process", "command": "./run.sh" },
        "agentTools": [tool("shell_hello")],
    });
    write_manifest(
        &folder,
        &support::changed(support::fake_manifest(), changes),
    );
    write_program(&folder.join("run.sh"), SHELL_PLUGIN);
    let plugins = Plugins::new(home.start_with(vec![("PATH".into(), "/usr/bin:/bin".into())]));
    allow(&plugins, "shell.plugin").await;
    assert_eq!(
        call(&plugins, "shell_hello", json!({})).await.said(),
        "hello from sh"
    );
    plugins.stop().await;
}

/// A plugin of the repository, as a user turns it on and with the kit it is written with.
#[tokio::test]
async fn the_plugins_of_the_repository_run_on_the_node_of_the_user() {
    let home = Home::new();
    let mut start = home.start();
    (start.places.bundled, start.places.catalog) = (None, None);
    start.places.extra = vec![home.root.join("dev")];
    let own = home.root.join("dev");
    fs::create_dir_all(&own).unwrap();
    write_starter(Starter::Tool, "Me", "Word counter", &own).unwrap();
    let plugins = Plugins::new(start);
    let enabled = plugins.enable("uncut.link-import").await.unwrap();
    allow(&plugins, &enabled.id).await;
    allow(&plugins, "me.word-counter").await;

    let project = home.root.join("Film.uncut");
    fs::create_dir(&project).unwrap();
    let film = json!({ "tracks": [{ "items": [{ "id": "t", "text": "One [[two]] three" }] }] });
    fs::write(project.join("project.json"), film.to_string()).unwrap();
    let counting = Call {
        tool: "me_word_counter_word_count".into(),
        ..Call::default()
    };
    let called = plugins.call_tool(counting, Some(&project)).await.unwrap();
    assert_eq!(
        called.result.structured.unwrap()["words"],
        3,
        "{:?}",
        called.result.content
    );
    let check = Call {
        tool: "check".into(),
        ..Call::default()
    };
    let answer = call_own(&plugins, "uncut.link-import", check).await;
    assert!(answer.structured.is_some() || !answer.said().is_empty());
    assert!(
        !answer.said().contains("couldn't start"),
        "{}",
        answer.said()
    );
    assert_eq!(plugins.host().running().len(), 2);
    plugins.stop().await;
}

fn program_on_path(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|folder| folder.join(name))
        .find(|file| file.is_file())
}

#[tokio::test]
async fn a_node_that_is_too_old_is_passed_over_and_none_is_said_plainly() {
    let home = Home::new();
    home.fake("dev/fake", json!({}));
    let old = home.root.join("old");
    fs::create_dir(&old).unwrap();
    write_program(&old.join("node"), "#!/bin/sh\necho v20.19.0\n");
    let plugins = Plugins::new(home.start_with(vec![("PATH".into(), old.clone().into())]));
    allow(&plugins, FAKE).await;
    let refused = call(&plugins, "fake_echo", json!({})).await;
    assert!(
        refused.said().contains("it needs Node 22.18 or newer"),
        "{}",
        refused.said()
    );

    let new = home.root.join("new");
    fs::create_dir(&new).unwrap();
    std::os::unix::fs::symlink(program_on_path("node").unwrap(), new.join("node")).unwrap();
    let both = std::env::join_paths([old, new]).unwrap();
    let plugins = Plugins::new(home.start_with(vec![("PATH".into(), both)]));
    let answer = call(&plugins, "fake_echo", json!({ "text": "new" })).await;
    assert_eq!(answer.said(), "fake_echo: new");
    plugins.stop().await;
}

#[tokio::test]
async fn bun_runs_them_where_there_is_no_node() {
    let Some(bun) = program_on_path("bun") else {
        eprintln!("not checked: this computer has no Bun");
        return;
    };
    let home = Home::new();
    home.fake("dev/fake", json!({}));
    let folder = home.root.join("bin");
    fs::create_dir(&folder).unwrap();
    std::os::unix::fs::symlink(bun, folder.join("bun")).unwrap();
    let plugins = Plugins::new(home.start_with(vec![
        ("PATH".into(), folder.into()),
        ("HOME".into(), home.root.clone().into()),
    ]));
    allow(&plugins, FAKE).await;
    let answer = call(&plugins, "fake_echo", json!({ "text": "bun" })).await;
    assert_eq!(answer.said(), "fake_echo: bun");
    plugins.stop().await;
}

#[tokio::test]
async fn how_far_a_call_is_reaches_the_caller() {
    let home = Home::new();
    let folder = home.root.join("dev/steps");
    let changes = json!({
        "id": "steps.plugin", "runtime": { "type": "process", "command": "./run.sh" },
        "agentTools": [tool("steps_go")],
    });
    write_manifest(
        &folder,
        &support::changed(support::fake_manifest(), changes),
    );
    let told = r#"*'"tools/call"'*) token=$(printf '%s' "$line" | sed -n 's/.*"progressToken":\([^,}]*\).*/\1/p'); echo "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{\"progressToken\":$token,\"progress\":1,\"total\":2,\"message\":\"Half\"}}"; echo "#;
    let program = SHELL_PLUGIN.replace(r#"*'"tools/call"'*) echo "#, told);
    write_program(&folder.join("run.sh"), &program);
    let plugins = home.plugins();
    allow(&plugins, "steps.plugin").await;
    let steps = Arc::<Mutex<Vec<_>>>::default();
    let seen = Arc::clone(&steps);
    let going = Call {
        tool: "steps_go".into(),
        progress: Some(Arc::new(move |step| {
            seen.lock().unwrap().push(step.message)
        })),
        ..Call::default()
    };
    call_own(&plugins, "steps.plugin", going).await;
    assert_eq!(*steps.lock().unwrap(), [Some("Half".to_string())]);
    plugins.stop().await;
}

/// An Uncut that is killed can't tidy up. Its plugins end all the same.
#[tokio::test]
async fn nothing_outlives_an_uncut_that_is_killed() {
    let home = Home::new();
    stubborn(&home).await;
    let mut victim = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "plays_an_uncut_that_is_killed", "--nocapture"])
        .env(VICTIM, &home.root)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    assert!(until(|| !started(&home).is_empty()).await);
    let process = started(&home)[0];
    assert!(is_alive(process));
    victim.kill().unwrap();
    victim.wait().unwrap();
    assert!(is_gone(process).await);
}

#[tokio::test]
async fn plays_an_uncut_that_is_killed() {
    let Some(root) = std::env::var_os(VICTIM) else {
        return;
    };
    let root = std::path::PathBuf::from(root);
    let mut variables = support::basic_variables();
    variables.push(("FAKE_PLUGIN_LOG".into(), root.join("log").into()));
    let plugins = Plugins::new(uncut_plugins::Start {
        data_folder: root.join("data"),
        places: uncut_plugins::Places {
            extra: vec![root.join("dev")],
            bundled: Some(root.join("bundled")),
            catalog: Some(root.join("catalog")),
        },
        reserved: uncut_plugins::Reserved::default(),
        variables: Arc::new(move || {
            let variables = variables.clone();
            Box::pin(async move { variables })
        }),
        skills_off: Vec::new(),
    });
    call(&plugins, "stubborn_start", json!({})).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
}

#[tokio::test]
async fn a_new_plugin_adds_one_of_each_and_never_replaces_a_folder() {
    let home = Home::new();
    let own = home.root.join("own");
    fs::create_dir(&own).unwrap();
    let folder = write_starter(Starter::Pack, "Me", "Late \"night\" kit", &own).unwrap();
    assert_eq!(folder, own.join("me-late-night-kit"));
    assert!(write_starter(Starter::Pack, "Me", "Late night kit", &own).is_err());
    let plugins = home.plugins();
    let source = folder.display().to_string();
    let asked = InstallPlugin {
        source,
        git_ref: None,
        replace_bundled: None,
    };
    let there = plugins.install(asked).await.unwrap();
    allow(&plugins, "me.late-night-kit").await;
    let kit = there.plugins.iter().find(|it| it.id == "me.late-night-kit");
    let kit = kit.unwrap();
    assert_eq!(kit.name, "Late \"night\" kit");
    assert!(kit.warnings.is_empty(), "{:?}", kit.warnings);
    let added = plugins.contributions().await;
    let shown = added.shown();
    let counts = [
        shown.looks.len(),
        shown.components.len(),
        shown.filters.unwrap_or_default().len(),
        shown.shaders.unwrap_or_default().len(),
        shown.rules.len(),
    ];
    assert_eq!(counts, [1; 5]);
    let skills = plugins.skills().await;
    assert_eq!(skills.last().unwrap().name, "me-late-night-kit-titles");
    plugins.stop().await;
}

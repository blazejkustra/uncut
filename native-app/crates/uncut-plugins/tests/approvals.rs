//! A plugin's program never runs before the user has seen it as it is and allowed it.

mod support;

use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use support::{Home, allow, as_shown, call, find, is_alive, is_gone, write_manifest};
use uncut_plugins::{PluginReason, Plugins};
use uncut_protocol::PluginStatus;

async fn status(plugins: &Plugins, id: &str) -> PluginStatus {
    find(&plugins.list().await, id).status
}

fn change(folder: &Path, key: &str, value: Value) {
    let manifest = fs::read_to_string(folder.join(support::MANIFEST)).unwrap();
    let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
    manifest[key] = value;
    write_manifest(folder, &manifest);
}

#[tokio::test]
async fn nothing_runs_before_the_user_allows_it() {
    let home = Home::new();
    home.fake("dev/fake", json!({}));
    let plugins = home.plugins();
    let listed = plugins.list().await;
    assert_eq!(
        find(&listed, "fake.capture").asks,
        [
            "It runs as a program on this Mac with your rights: it can do anything you can, including reading and changing your files. Allow it only if you trust where it came from.",
            "It says it will start other programs and add media files.",
        ]
    );
    let refused = call(&plugins, "fake_echo", json!({ "text": "hi" })).await;
    assert!(refused.is_error);
    assert!(
        refused
            .said()
            .contains("Fake capture (fake.capture) isn't allowed to run yet.")
    );
    assert!(
        plugins.tools().await.is_empty(),
        "the agent doesn't hear of its tools"
    );
    assert!(home.logged().is_empty(), "it never started");
    allow(&plugins, "fake.capture").await;
    let answer = call(&plugins, "fake_echo", json!({ "text": "hi" })).await;
    assert_eq!(answer.said(), "fake_echo: hi");
    plugins.stop().await;
}

/// Each of these is another program than the one the user allowed.
#[tokio::test]
async fn a_changed_plugin_has_to_be_allowed_again() {
    let changes = [
        (
            "runtime",
            json!({ "type": "process", "command": "bun", "args": ["server.ts", "--from-manifest"] }),
        ),
        (
            "runtime",
            json!({ "type": "process", "command": "node", "args": ["other.ts", "--from-manifest"] }),
        ),
        (
            "runtime",
            json!({ "type": "process", "command": "node", "args": ["server.ts"] }),
        ),
        (
            "capabilities",
            json!(["process:spawn", "media:write", "network"]),
        ),
        (
            "contributes",
            json!({ "skills": [{ "name": "new-skill", "description": "New.", "instructions": "Do it." }] }),
        ),
    ];
    for (key, value) in changes {
        let home = Home::new();
        let folder = home.fake("dev/fake", json!({}));
        let plugins = home.plugins();
        allow(&plugins, "fake.capture").await;
        let answer = call(&plugins, "fake_env", json!({})).await;
        let facts: Value = serde_json::from_str(&answer.said()).unwrap();
        let process = facts["pid"].as_i64().unwrap();
        assert!(is_alive(process));

        change(&folder, key, value.clone());
        assert_eq!(
            status(&plugins, "fake.capture").await,
            PluginStatus::NeedsApproval,
            "{key}: {value}"
        );
        assert!(
            is_gone(process).await,
            "the allowed copy stops when it isn't there any more"
        );
        let refused = call(&plugins, "fake_echo", json!({})).await;
        assert!(
            refused
                .said()
                .contains("It changed since the user allowed it"),
            "{}",
            refused.said()
        );
        assert!(plugins.host().running().is_empty());
    }
}

#[tokio::test]
async fn other_words_in_an_allowed_skill_have_to_be_allowed_again() {
    let saying = |instructions: &str| json!({ "skills": [{ "name": "own-skill", "description": "Own.", "instructions": instructions }] });
    let home = Home::new();
    let folder = home.fake("dev/fake", json!({ "contributes": saying("Do it.") }));
    let plugins = home.plugins();
    allow(&plugins, "fake.capture").await;
    change(&folder, "contributes", saying("Do something else."));
    assert_eq!(
        status(&plugins, "fake.capture").await,
        PluginStatus::NeedsApproval
    );
}

#[tokio::test]
async fn an_approval_is_for_one_folder() {
    let home = Home::new();
    let first = home.fake("dev/a", json!({}));
    let plugins = home.plugins();
    allow(&plugins, "fake.capture").await;
    home.fake("dev/b", json!({}));
    fs::remove_dir_all(first).unwrap();
    assert_eq!(
        status(&plugins, "fake.capture").await,
        PluginStatus::NeedsApproval
    );
}

#[tokio::test]
async fn asking_for_less_keeps_the_approval() {
    let home = Home::new();
    let folder = home.fake("dev/fake", json!({}));
    let plugins = home.plugins();
    allow(&plugins, "fake.capture").await;
    change(&folder, "capabilities", json!(["media:write"]));
    assert_eq!(status(&plugins, "fake.capture").await, PluginStatus::Ready);
}

/// The plugin changes between the moment the user reads and the moment they click.
#[tokio::test]
async fn only_what_was_shown_is_allowed() {
    let home = Home::new();
    let folder = home.fake("dev/fake", json!({}));
    let plugins = home.plugins();
    let shown = as_shown(find(&plugins.list().await, "fake.capture"));
    change(
        &folder,
        "capabilities",
        json!(["process:spawn", "media:write", "network"]),
    );
    let refused = plugins.approve(&shown).await.unwrap_err();
    assert_eq!(refused.reason, PluginReason::Changed);

    let mut elsewhere = as_shown(find(&plugins.list().await, "fake.capture"));
    elsewhere.dir = home.root.display().to_string();
    assert_eq!(
        plugins.approve(&elsewhere).await.unwrap_err().reason,
        PluginReason::Changed
    );

    change(
        &folder,
        "contributes",
        json!({ "skills": [{ "name": "s", "description": "S.", "instructions": "One." }] }),
    );
    let shown = as_shown(find(&plugins.list().await, "fake.capture"));
    change(
        &folder,
        "contributes",
        json!({ "skills": [{ "name": "s", "description": "S.", "instructions": "Two." }] }),
    );
    assert_eq!(
        plugins.approve(&shown).await.unwrap_err().reason,
        PluginReason::Changed
    );
    assert_eq!(
        status(&plugins, "fake.capture").await,
        PluginStatus::NeedsApproval
    );
}

/// Each of these is another program under the same name, folder and rights.
#[tokio::test]
async fn an_approval_is_for_the_program_that_was_shown() {
    let home = Home::new();
    let folder = home.fake("dev/fake", json!({}));
    let plugins = home.plugins();
    let first = find(&plugins.list().await, "fake.capture").clone();
    let command = first.command.clone().unwrap();
    assert!(
        command.len() > 1,
        "the program with its arguments: {command:?}"
    );
    for (key, value) in [
        ("runtime", json!({ "type": "process", "command": "other" })),
        (
            "runtime",
            json!({ "type": "process", "command": command[0], "args": ["other.ts"] }),
        ),
        (
            "runtime",
            json!({ "type": "process", "command": command[0], "args": ["third.ts"] }),
        ),
        ("version", json!("9.9.9")),
    ] {
        let shown = as_shown(find(&plugins.list().await, "fake.capture"));
        change(&folder, key, value.clone());
        let refused = plugins.approve(&shown).await.unwrap_err();
        assert_eq!(refused.reason, PluginReason::Changed, "{key}: {value}");
        assert_eq!(
            status(&plugins, "fake.capture").await,
            PluginStatus::NeedsApproval
        );
    }
    let mut unseen = as_shown(find(&plugins.list().await, "fake.capture"));
    unseen.fingerprint = None;
    let refused = plugins.approve(&unseen).await.unwrap_err();
    assert_eq!(refused.reason, PluginReason::Changed);
}

#[tokio::test]
async fn an_approval_taken_back_stops_the_program() {
    let home = Home::new();
    home.fake("dev/fake", json!({}));
    let plugins = home.plugins();
    allow(&plugins, "fake.capture").await;
    call(&plugins, "fake_echo", json!({})).await;
    let process = home.logged()[0]["pid"].as_i64().unwrap();
    let after = plugins.revoke("fake.capture").await.unwrap();
    assert_eq!(
        find(&after, "fake.capture").status,
        PluginStatus::NeedsApproval
    );
    assert!(is_gone(process).await);
    assert!(call(&plugins, "fake_echo", json!({})).await.is_error);
    assert_eq!(
        plugins.revoke("no.such").await.unwrap_err().reason,
        PluginReason::UnknownPlugin
    );
}

#[tokio::test]
async fn a_bundled_plugin_is_always_allowed() {
    let home = Home::new();
    home.fake("bundled/fake", json!({}));
    let plugins = home.plugins();
    assert_eq!(status(&plugins, "fake.capture").await, PluginStatus::Ready);
    let refused = plugins.revoke("fake.capture").await.unwrap_err();
    assert_eq!(refused.reason, PluginReason::Bundled);
}

/// The approvals of the TypeScript app hold here too.
#[tokio::test]
async fn approvals_are_kept_in_the_settings_of_the_app() {
    let home = Home::new();
    let folder = home.fake("dev/fake", json!({}));
    let settings = json!({ "pluginApprovals": { "fake.capture": {
        "dir": folder, "version": "0.1.0", "command": "node", "args": ["server.ts", "--from-manifest"],
        "capabilities": ["process:spawn", "media:write"], "approvedAt": "2026-10-14T07:40:54.000Z",
    } } });
    fs::write(home.data().join("settings.json"), settings.to_string()).unwrap();
    assert_eq!(
        status(&home.plugins(), "fake.capture").await,
        PluginStatus::Ready
    );
}

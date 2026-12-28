//! Which plugins are found, and what the others are told.

mod support;

use std::fs;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::json;
use support::{Home, changed, fake_manifest, find, repository, tool, write_manifest};
use uncut_plugins::{Call, PluginResult, Plugins, Provider};
use uncut_protocol::{PluginSource, PluginStatus};

fn left_out(plugins: &[uncut_protocol::PluginInfo], folder: &str) -> String {
    let mut plugins = plugins.iter();
    let plugin = plugins.find(|plugin| plugin.dir.ends_with(folder)).unwrap();
    assert_eq!(plugin.status, PluginStatus::Broken, "{folder}");
    plugin.problem.clone().unwrap()
}

#[tokio::test]
async fn the_first_of_an_id_wins_and_broken_ones_say_why() {
    let home = Home::new();
    let fake = home.fake("dev/fake", json!({}));
    home.fake("data/plugins/fake-copy", json!({}));
    home.fake(
        "data/plugins/other",
        json!({ "id": "other.tool", "name": "Other", "agentTools": [tool("other_echo"), tool("project_read"), tool("fake_echo")] }),
    );
    let long = "a".repeat(53);
    home.fake(
        "dev/bad-tools",
        json!({ "id": "bad.tools", "name": "Bad tools", "agentTools": [
            tool("bad_ok"),
            tool(&long),
            { "name": "bad_schema", "description": "x", "inputSchema": { "type": "string" } },
            { "name": "bad_empty", "description": "x", "inputSchema": {} },
        ] }),
    );
    home.fake(
        "bundled/shipped",
        json!({ "id": "shipped.tool", "name": "Shipped", "agentTools": [tool("shipped_echo")] }),
    );
    fs::create_dir(home.root.join("dev/not-json")).unwrap();
    fs::write(
        home.root.join("dev/not-json").join(support::MANIFEST),
        "{ nope",
    )
    .unwrap();
    home.fake(
        "dev/bad-schema",
        json!({ "id": "Bad Id", "version": "one" }),
    );
    home.fake(
        "dev/html",
        json!({ "id": "html.thing", "runtime": { "type": "html" } }),
    );
    home.fake("dev/builtin-id", json!({ "id": "transition.crossfade" }));
    home.fake(
        "dev/no-command",
        json!({ "id": "no.command", "runtime": { "type": "process" } }),
    );
    home.fake(
        "dev/newer",
        json!({ "id": "newer.one", "apiVersion": "uncut.module/2" }),
    );
    fs::create_dir(home.root.join("dev/just-a-folder")).unwrap();
    fs::write(home.root.join("dev/stray.json"), "{}").unwrap();

    let plugins = home.plugins().list().await;
    let usable: Vec<_> = plugins
        .iter()
        .filter(|plugin| plugin.status != PluginStatus::Broken)
        .map(|plugin| (plugin.id.as_str(), plugin.source))
        .collect();
    assert_eq!(
        usable,
        [
            ("bad.tools", PluginSource::User),
            ("fake.capture", PluginSource::User),
            ("other.tool", PluginSource::User),
            ("shipped.tool", PluginSource::Bundled),
        ]
    );
    assert_eq!(
        find(&plugins, "fake.capture").dir,
        fake.display().to_string()
    );
    let bad = find(&plugins, "bad.tools");
    assert_eq!(bad.tools, ["bad_ok"]);
    assert_eq!(
        bad.warnings,
        [
            format!("Its tool {long} is left out: a tool name can have at most 52 letters, digits, _ or -."),
            "Its tool bad_schema is left out: its inputSchema must be an object schema ({\"type\":\"object\", ...}).".to_string(),
            "Its tool bad_empty is left out: its inputSchema must be an object schema ({\"type\":\"object\", ...}).".to_string(),
        ]
    );
    let other = find(&plugins, "other.tool");
    assert_eq!(other.tools, ["other_echo"]);
    assert_eq!(
        other.warnings,
        [
            "Its tool project_read is left out: Uncut has a tool with that name.",
            "Its tool fake_echo is left out: the plugin fake.capture has one with that name.",
        ]
    );

    assert!(left_out(&plugins, "not-json").starts_with("Its uncut.module.json isn't valid JSON"));
    let problem = left_out(&plugins, "bad-schema");
    assert!(
        problem.contains("doesn't match the module format: /id must match pattern"),
        "{problem}"
    );
    assert!(left_out(&plugins, "html").contains("only \"process\" and \"data\" plugins load"));
    assert_eq!(
        left_out(&plugins, "no-command"),
        "Its runtime has no command, so Uncut can't start it."
    );
    assert_eq!(
        left_out(&plugins, "builtin-id"),
        "Its id transition.crossfade belongs to a built-in module."
    );
    assert!(left_out(&plugins, "newer").contains("newer than this Uncut understands"));
    assert_eq!(
        left_out(&plugins, "fake-copy"),
        format!(
            "Another plugin with the id fake.capture comes first ({}), so this one is skipped.",
            fake.display()
        )
    );
}

#[tokio::test]
async fn a_program_without_tools_is_warned_about() {
    let home = Home::new();
    home.fake("dev/plain", json!({ "id": "plain.tool", "agentTools": [] }));
    let plugins = home.plugins().list().await;
    let plain = find(&plugins, "plain.tool");
    assert_eq!(
        plain.warnings,
        ["It has no agent tools, so the agent can't use it."]
    );
}

fn look(way_in: &str) -> serde_json::Value {
    json!({
        "size": 0.06, "weight": 600, "font": "DM Sans", "tracking": -0.02, "lineHeight": 1.1,
        "color": "#111111", "align": "center", "w": 0.6, "x": 0.2, "y": 0.44, "text": "Big",
        "animation": { "in": { "module": way_in, "seconds": 0.3 } },
    })
}

#[tokio::test]
async fn data_plugins_add_things_only_once_they_are_allowed() {
    let home = Home::new();
    let folder = home.root.join("dev/kit");
    write_manifest(
        &folder,
        &json!({
            "manifest": "uncut.module/0", "apiVersion": "uncut.module/1",
            "id": "acme.kit", "kind": "pack", "name": "Kit", "version": "1.0.0",
            "runtime": { "type": "data" },
            "contributes": {
                "looks": [
                    { "id": "acme.kit.big", "name": "Big", "look": look("move.fade") },
                    { "id": "acme.kit.odd", "name": "Odd", "look": look("move.nowhere") },
                    { "id": "other.kit.big", "name": "Other", "look": look("move.fade") },
                ],
                "components": [
                    { "id": "acme.kit.badge", "name": "Badge", "template": "<b>{{label}}</b>",
                      "params": { "type": "object", "properties": { "label": { "type": "string", "default": "New" } } } },
                    { "id": "acme.kit.old", "name": "Old", "template": "<b>x</b>" },
                    { "id": "acme.kit.bad", "name": "Bad", "template": "<img onerror=x>" },
                ],
                "rules": [
                    { "id": "acme.kit.short", "title": "Short", "description": "Few words.", "rule": { "type": "max-words", "max": 8 } },
                    { "id": "acme.kit.own", "title": "Own", "description": "Its own.", "rule": { "type": "process" } },
                ],
                "skills": [{ "name": "acme-style", "title": "Acme style", "description": "How Acme looks.", "instructions": "Use big text." }],
            },
        }),
    );
    fs::write(
        folder.join("acme.kit.badge.js"),
        "export default () => null;\n",
    )
    .unwrap();
    let plugins = home.plugins();
    let listed = plugins.list().await;
    let kit = find(&listed, "acme.kit");
    assert_eq!(kit.status, PluginStatus::NeedsApproval, "{:?}", kit.problem);
    assert_eq!(kit.runs, Some(false));
    let warned = kit.warnings.join("\n");
    for id in [
        "acme.kit.odd",
        "other.kit.big",
        "acme.kit.old",
        "acme.kit.bad",
        "acme.kit.own",
    ] {
        assert!(warned.contains(id), "{id} isn't in: {warned}");
    }
    assert!(plugins.contributions().await.shown().looks.is_empty());
    assert!(
        plugins
            .skills()
            .await
            .iter()
            .all(|skill| skill.name != "acme-style")
    );

    support::allow(&plugins, "acme.kit").await;
    let added = plugins.contributions().await;
    let shown = added.shown();
    assert_eq!(shown.looks.len(), 1);
    assert_eq!(shown.looks[0]["pluginName"], "Kit");
    assert_eq!(shown.components.len(), 1);
    assert_eq!(shown.components[0].defaults, json!({ "label": "New" }));
    assert!(added.components[0].scene.contains("export default"));
    assert_eq!(shown.rules.len(), 1);
    assert_eq!(plugins.skills().await.last().unwrap().name, "acme-style");
}

#[tokio::test]
async fn the_plugins_inside_this_program_are_those_of_the_repository() {
    let home = Home::new();
    let mut start = home.start();
    (start.places.bundled, start.places.catalog) = (None, None);
    let plugins = Plugins::new(start);
    let list = plugins.list().await;
    let ids: Vec<_> = list.iter().map(|plugin| plugin.id.as_str()).collect();
    let named = fs::read_to_string(repository("plugins/bundled.json")).unwrap();
    let named: serde_json::Value = serde_json::from_str(&named).unwrap();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(json!(sorted), named["bundled"]);
    for plugin in &list {
        assert_eq!(plugin.source, PluginSource::Bundled);
        assert_eq!(plugin.status, PluginStatus::Ready, "{:?}", plugin.problem);
        assert!(plugin.icon.is_some(), "{} has no icon", plugin.id);
    }
    let catalog = plugins.catalog().await;
    assert_eq!(catalog.problems, [""; 0]);
    let ids: Vec<_> = catalog
        .plugins
        .iter()
        .map(|plugin| plugin.id.as_str())
        .collect();
    assert!(ids.contains(&"uncut.link-import"), "{ids:?}");
    assert!(catalog.plugins.iter().all(|plugin| !plugin.enabled));
}

struct ByUncut;

impl Provider for ByUncut {
    fn call(&self, _: Call) -> Pin<Box<dyn Future<Output = PluginResult> + Send>> {
        Box::pin(async { PluginResult::error("Uncut answers") })
    }
}

#[tokio::test]
async fn a_shipped_plugin_that_uncut_works_for_is_added_with_one_press() {
    let home = Home::new();
    let mut start = home.start();
    (start.places.bundled, start.places.catalog) = (None, None);
    let plugins = Plugins::new(start);
    plugins.provide("argent.capture", Arc::new(ByUncut));
    assert!(plugins.tools().await.is_empty());
    let added = plugins.enable("argent.capture").await.unwrap();
    let row = support::find(&added.plugins, "argent.capture");
    assert_eq!(row.status, PluginStatus::Ready);
    assert_eq!(
        (row.asks[0].as_str(), &row.command),
        ("It is made by Uncut and works inside it.", &None)
    );
    let answer = support::call(&plugins, "argent_list_devices", json!({})).await;
    assert_eq!(answer.first_text(), "Uncut answers");

    plugins.disable("argent.capture").await.unwrap();
    assert!(plugins.tools().await.is_empty());
}

#[test]
fn the_fake_manifest_can_be_changed() {
    let manifest = changed(fake_manifest(), json!({ "id": "x.y", "capture": null }));
    assert_eq!(manifest["id"], "x.y");
    assert!(manifest.get("capture").is_none());
}

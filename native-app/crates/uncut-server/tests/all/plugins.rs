//! Plugins over the connection: the catalog, approvals, what they add, and their checks.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::support::{Connection, Server, read_project};
use serde_json::{Value, json};
use uncut_server::{Starter, write_starter};

const STICKER: &str = "taste.extra.sticker";
const TASTE: &str = "taste.extra";
const CHECKER: &str = "proc.checks";

fn repository(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(path)
}

/// The TypeScript app's fake plugin with other fields in its manifest.
fn fake(folder: &Path, changes: Value) {
    let from = repository("native-app/judge/fakes/fake-plugin");
    fs::create_dir_all(folder).unwrap();
    fs::copy(from.join("server.ts"), folder.join("server.ts")).unwrap();
    let manifest = fs::read_to_string(from.join("uncut.module.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
    for (key, value) in changes.as_object().unwrap() {
        manifest[key] = value.clone();
    }
    fs::write(folder.join("uncut.module.json"), manifest.to_string()).unwrap();
}

const STYLE: &str = "acme.style";

/// A plugin with a skill that has the name of one of Uncut's, and one with its own name.
fn style() -> Value {
    let skill = |name: &str, title: &str| json!({ "name": name, "title": title, "description": "How Acme looks.", "instructions": "Use big text." });
    json!({
        "manifest": "uncut.module/0", "apiVersion": "uncut.module/1",
        "id": STYLE, "kind": "pack", "name": "Acme", "version": "1.0.0",
        "runtime": { "type": "data" },
        "contributes": { "skills": [skill("acme-style", "Acme style"), skill("explainer", "Not Uncut's")] },
    })
}

fn checker() -> Value {
    json!({
        "id": CHECKER,
        "name": "Proc checks",
        "agentTools": [],
        "runtime": { "type": "process", "command": "node", "args": ["server.ts", "--contributions-test"] },
        "contributes": { "rules": [
            { "id": "proc.checks.house", "title": "House rule", "rule": { "type": "process" } },
        ] },
    })
}

fn server() -> Server {
    Server::start_with(|folder, mut options| {
        let dev = folder.canonicalize().unwrap().join("dev");
        fake(&dev.join("proc"), checker());
        fs::create_dir(dev.join("style")).unwrap();
        fs::write(dev.join("style/uncut.module.json"), style().to_string()).unwrap();
        options.plugin_places.extra = vec![dev];
        options
    })
}

fn find(list: &Value, id: &str) -> Option<Value> {
    let list = list.get("plugins").unwrap_or(list);
    list.as_array()
        .unwrap()
        .iter()
        .find(|plugin| plugin["id"] == id)
        .cloned()
}

fn listed(client: &mut Connection, id: &str) -> Option<Value> {
    find(&client.ok("plugins.list", json!({})), id)
}

fn approval_of(row: &Value) -> Value {
    json!({
        "id": row["id"],
        "dir": row["dir"],
        "capabilities": row["capabilities"],
        "fingerprint": row["fingerprint"],
    })
}

fn allow(client: &mut Connection, id: &str) {
    let row = listed(client, id).unwrap();
    let mut shown = approval_of(&row);
    if let Some(skills) = row.get("skillsHash") {
        shown["skills"] = skills.clone();
    }
    let after = client.ok("plugins.approve", shown);
    assert_eq!(find(&after, id).unwrap()["status"], "ready");
}

fn ids(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|one| one["id"].as_str().unwrap())
        .collect()
}

#[test]
fn a_plugin_of_the_catalog_adds_things_only_while_it_is_allowed() {
    let server = server();
    let mut client = server.connect();
    let nothing =
        json!({ "looks": [], "components": [], "rules": [], "filters": [], "shaders": [] });
    assert_eq!(client.ok("plugins.contributions", json!({})), nothing);
    let entry = find(&client.ok("plugins.catalog", json!({})), TASTE).unwrap();
    assert_eq!(
        (&entry["enabled"], &entry["runs"]),
        (&json!(false), &json!(false))
    );
    assert_eq!(
        listed(&mut client, TASTE),
        None,
        "not there until it is enabled"
    );

    let enabled = client.ok("plugins.enable", json!({ "id": TASTE }));
    let row = find(&enabled, TASTE).unwrap();
    assert_eq!(
        (&row["status"], &row["origin"]["kind"]),
        (&json!("needs-approval"), &json!("catalog"))
    );
    assert!(
        row["asks"][0]
            .as_str()
            .unwrap()
            .contains("doesn't run a program")
    );
    assert_eq!(client.ok("plugins.contributions", json!({})), nothing);

    let film = server.film(&mut client);
    let refused = client.error("plugins.addComponent", json!({ "id": STICKER }));
    assert_eq!(
        (&refused["_tag"], &refused["reason"]),
        (&json!("PluginError"), &json!("unknown-plugin"))
    );

    allow(&mut client, TASTE);
    let added = client.ok("plugins.contributions", json!({}));
    assert_eq!(ids(&added["looks"]), ["taste.extra.soft-card"]);
    assert_eq!(ids(&added["components"]), [STICKER]);
    assert_eq!(
        ids(&added["rules"]),
        ["taste.extra.end-card", "taste.extra.banned-phrases"]
    );
    assert_eq!(added["components"][0].get("template"), None);
    let component = client.ok("plugins.addComponent", json!({ "id": STICKER }));
    assert_eq!(
        component["props"],
        json!({ "label": "New", "color": "#FFD84D" })
    );
    let again = client.ok("plugins.addComponent", json!({ "id": STICKER }));
    assert_eq!(again["src"], component["src"], "one copy");
    let copy = film.join(component["src"].as_str().unwrap());
    assert!(copy.starts_with(film.join("graphics")) && copy.is_file());

    client.ok("plugins.disable", json!({ "id": TASTE }));
    assert_eq!(listed(&mut client, TASTE), None);
    assert_eq!(client.ok("plugins.contributions", json!({})), nothing);
    assert!(copy.is_file(), "the project keeps its copy");
}

#[test]
fn skills_come_from_uncut_and_from_plugins_once_they_are_allowed() {
    let server = server();
    let mut client = server.connect();
    let skills = |client: &mut Connection| client.ok("brand.get", json!({}))["skills"].clone();
    let own = skills(&mut client);
    let names: Vec<_> = own.as_array().unwrap().iter().collect();
    assert_eq!(names.len(), 15);
    assert_eq!(names[0]["name"], "B-roll over dialogue");
    assert!(
        names
            .iter()
            .all(|skill| skill["builtin"] == true && skill["plugin"] == "uncut.skills")
    );

    allow(&mut client, STYLE);
    let with_style = skills(&mut client);
    assert_eq!(with_style.as_array().unwrap().len(), 16);
    assert_eq!(
        with_style[0],
        json!({
            "id": "acme-style", "name": "Acme style", "scope": "global",
            "description": "How Acme looks.", "body": "Use big text.",
            "plugin": STYLE, "pluginName": "Acme",
        })
    );
    client.ok("plugins.revoke", json!({ "id": STYLE }));
    assert_eq!(skills(&mut client), own);
}

#[test]
fn one_from_a_folder_is_not_disabled_as_if_from_the_catalog() {
    let server = server();
    let mut client = server.connect();
    let source = repository("plugins/catalog/taste-extra")
        .display()
        .to_string();
    client.ok("plugins.install", json!({ "source": source }));
    let entry = find(&client.ok("plugins.catalog", json!({})), TASTE).unwrap();
    assert_eq!(entry["enabled"], false);
    assert_eq!(
        client.error("plugins.disable", json!({ "id": TASTE }))["reason"],
        "not-removable"
    );
    assert!(listed(&mut client, TASTE).is_some());
}

#[test]
fn a_plugin_checks_the_open_project_once_it_is_allowed() {
    let server = server();
    let mut client = server.connect();
    let nothing = json!({ "checks": [], "notes": [] });
    assert_eq!(client.ok("plugins.check", json!({})), nothing, "no project");
    server.film(&mut client);
    assert_eq!(
        client.ok("plugins.check", json!({})),
        nothing,
        "not allowed"
    );
    allow(&mut client, CHECKER);
    let checked = client.ok("plugins.check", json!({}));
    assert_eq!(checked["notes"], json!([]));
    assert_eq!(ids(&checked["checks"]), ["proc.checks.house"]);
    let finding = &checked["checks"][0];
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("checked by the house rule"),
        "{finding}"
    );
    assert_eq!(finding["hint"], "Keep it.");
}

#[test]
fn a_check_that_never_answers_is_left_out_after_five_seconds() {
    let server = server();
    let mut client = server.connect();
    let parent = server.work().display().to_string();
    client.ok(
        "project.create",
        json!({ "parentDir": parent, "name": "Slow one" }),
    );
    allow(&mut client, CHECKER);
    let start = Instant::now();
    let checked = client.ok("plugins.check", json!({}));
    let took = start.elapsed().as_secs_f64();
    assert_eq!(checked["checks"], json!([]));
    let note = checked["notes"][0].as_str().unwrap();
    assert!(
        note.contains("Proc checks's own checks are left out this time"),
        "{note}"
    );
    assert!((4.5..15.0).contains(&took), "{took} s");
}

#[test]
fn installing_again_asks_again_and_removing_leaves_nothing() {
    let server = server();
    let mut client = server.connect();
    let source = server.work().join("source");
    fake(&source, json!({ "id": "installed.fake" }));
    let install = json!({ "source": source.display().to_string() });
    let installed = client.ok("plugins.install", install.clone());
    assert_eq!(installed["id"], "installed.fake");
    let row = find(&installed, "installed.fake").unwrap();
    assert_eq!(
        row["origin"],
        json!({ "kind": "folder", "source": source.display().to_string() })
    );
    let asks = row["asks"][0].as_str().unwrap();
    assert!(
        asks.contains("runs as a program on this Mac with your rights"),
        "{asks}"
    );
    allow(&mut client, "installed.fake");
    let again = client.ok("plugins.install", install);
    assert_eq!(
        find(&again, "installed.fake").unwrap()["status"],
        "needs-approval"
    );
    allow(&mut client, "installed.fake");
    let after = client.ok("plugins.uninstall", json!({ "id": "installed.fake" }));
    assert_eq!(find(&after, "installed.fake"), None);
    let data = server.work().join("data");
    assert!(!data.join("plugins/installed.fake").exists());
    let settings = fs::read_to_string(data.join("settings.json")).unwrap();
    assert!(!settings.contains("installed.fake"), "{settings}");
    for (id, reason) in [
        ("whisper.transcribe", "bundled"),
        (CHECKER, "not-removable"),
    ] {
        assert_eq!(
            client.error("plugins.uninstall", json!({ "id": id }))["reason"],
            reason
        );
    }
}

/// Another client can't have a plugin allowed that it didn't show.
#[test]
fn an_approval_names_what_was_shown() {
    let server = server();
    let mut client = server.connect();
    let row = listed(&mut client, CHECKER).unwrap();
    for changes in [
        json!({ "dir": "/tmp/elsewhere" }),
        json!({ "capabilities": ["network"] }),
        json!({ "fingerprint": null }),
        json!({ "fingerprint": "0123456789abcdef0123456789abcdef" }),
    ] {
        let mut shown = approval_of(&row);
        for (key, value) in changes.as_object().unwrap() {
            shown[key] = value.clone();
        }
        client.error("plugins.approve", shown);
    }
    assert_eq!(
        listed(&mut client, CHECKER).unwrap()["status"],
        "needs-approval"
    );
}

#[test]
fn a_plugin_ends_with_the_service_and_writes_nothing_to_the_project() {
    let server = server();
    let mut client = server.connect();
    let film = server.film(&mut client);
    let before = read_project(&film);
    allow(&mut client, CHECKER);
    client.ok("plugins.check", json!({}));
    let mine = server.work().join("dev/proc").display().to_string();
    assert_eq!(processes_in(&mine), 1);
    drop(client);
    let folder = server.folder.path().to_path_buf();
    drop(server.listening);
    drop(server.service);
    assert_eq!(processes_in(&mine), 0, "a program of a plugin was left");
    assert_eq!(read_project(&film), before);
    drop(folder);
}

/// The plugins' programs run in their own folder. On Linux Node calls itself MainThread.
fn processes_in(folder: &str) -> usize {
    let found = std::process::Command::new("lsof")
        .args(["-a", "-d", "cwd", "-c", "node", "-c", "MainThread", "-Fn"])
        .output();
    let found = String::from_utf8(found.unwrap().stdout).unwrap();
    found
        .lines()
        .filter(|line| line.strip_prefix('n') == Some(folder))
        .count()
}

fn check(folder: &Path) -> (bool, String) {
    let checked = Command::new(env!("CARGO_BIN_EXE_uncut-server"))
        .arg("check-plugin")
        .arg(folder)
        .output()
        .unwrap();
    let said = [checked.stdout, checked.stderr].concat();
    (checked.status.success(), String::from_utf8(said).unwrap())
}

#[test]
fn an_author_is_told_what_is_wrong_with_a_plugin() {
    let place = tempfile::tempdir().unwrap();
    for starter in [Starter::Pack, Starter::Tool] {
        let name = format!("{starter:?}");
        let folder = write_starter(starter, "Acme", &name, place.path()).unwrap();
        let fine = format!("acme.{} has no problems.\n", name.to_lowercase());
        assert_eq!(check(&folder), (true, fine));
    }

    let pack = place.path().join("acme-pack");
    let file = pack.join("uncut.module.json");
    let manifest = fs::read_to_string(&file).unwrap();
    let manifest = manifest
        .replace("move.fade", "move.wobble")
        .replace("frame(uv).rgb;", "frame(uv).rgb + nothing;");
    fs::write(&file, manifest).unwrap();
    let badge = pack.join("acme.pack.badge.js");
    fs::write(&badge, "export default () => missing();").unwrap();
    let (is_fine, said) = check(&pack);
    assert!(!is_fine);
    let lines: Vec<_> = said.lines().collect();
    let told = [
        "Its look acme.pack.headline is left out: its move move.wobble",
        "Its shader effect acme.pack.soft-edges fails: the shader",
        "Its component acme.pack.badge fails: ",
    ];
    for start in told {
        assert!(lines.iter().any(|line| line.starts_with(start)), "{said}");
    }

    let tool = place.path().join("acme-tool");
    fs::remove_file(tool.join("server.ts")).unwrap();
    assert_eq!(
        check(&tool).1,
        "Its program server.ts isn't in the folder.\n"
    );
    fs::write(tool.join("uncut.module.json"), "{").unwrap();
    assert!(check(&tool).1.contains("isn't valid JSON"));
}

#[test]
fn the_plugins_that_come_with_uncut_have_no_problems() {
    let folders = ["plugins", "plugins/catalog"].map(|folder| fs::read_dir(repository(folder)));
    let folders = folders.into_iter().flat_map(|entries| entries.unwrap());
    let folders: Vec<_> = folders.map(|entry| entry.unwrap().path()).collect();
    let plugins = folders
        .iter()
        .filter(|it| it.is_dir() && !it.ends_with("catalog"));
    let checks: Vec<_> = plugins.map(|it| (it, check(it))).collect();
    assert!(checks.len() > 6);
    for (folder, (is_fine, said)) in checks {
        assert!(is_fine, "{}: {said}", folder.display());
    }
}

use std::fs;
use std::path::Path;
use std::thread;

use uncut_store::{InstallKind, PluginApproval, PluginInstall, Recents, Settings};

fn approval(folder: &str) -> PluginApproval {
    PluginApproval {
        dir: folder.to_string(),
        version: "1.0.0".to_string(),
        command: "node".to_string(),
        args: vec!["main.js".to_string()],
        capabilities: Vec::new(),
        skills: None,
        approved_at: "2026-10-01T10:00:00.000Z".to_string(),
    }
}

fn install(folder: &str) -> PluginInstall {
    PluginInstall {
        dir: folder.to_string(),
        source: "https://example.com/p.git".to_string(),
        kind: InstallKind::Git,
        git_ref: Some("main".to_string()),
        commit: None,
        installed_at: "2026-10-01T10:00:00.000Z".to_string(),
    }
}

#[test]
fn settings_keep_what_they_do_not_know() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("settings.json");
    let settings = Settings::in_folder(folder.path());
    assert!(!settings.is_onboarded());
    assert_eq!(settings.telemetry_enabled(), None);
    fs::write(&file, r#"{"future": [1.0], "whisperModel": "base"}"#).unwrap();
    assert_eq!(settings.whisper_model().as_deref(), Some("base"));
    settings.set_onboarded().unwrap();
    settings.set_whisper_model("small").unwrap();
    settings.set_telemetry(None, Some(true)).unwrap();
    settings.set_telemetry(Some(false), None).unwrap();
    assert!(settings.is_onboarded());
    assert_eq!(settings.telemetry_enabled(), Some(false));
    assert!(settings.sends_crashes());
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "{\n  \"future\": [\n    1\n  ],\n  \"whisperModel\": \"small\",\n  \"onboarded\": true,\n  \"telemetry\": {\n    \"crashes\": true,\n    \"enabled\": false\n  }\n}\n"
    );
    fs::write(&file, "{ broken").unwrap();
    assert!(!settings.is_onboarded());
}

#[test]
fn an_installed_plugin_needs_allowing_again() {
    let folder = tempfile::tempdir().unwrap();
    let settings = Settings::in_folder(folder.path());
    settings
        .set_plugin_approval("p", Some(&approval("/p")))
        .unwrap();
    settings
        .set_plugin_approval("q", Some(&approval("/q")))
        .unwrap();
    assert_eq!(settings.plugin_approvals()["p"], approval("/p"));
    settings
        .set_plugin_install("p", Some(&install("/p")))
        .unwrap();
    assert_eq!(settings.plugin_installs()["p"], install("/p"));
    let approved: Vec<_> = settings.plugin_approvals().into_keys().collect();
    assert_eq!(approved, ["q"]);
    settings.set_plugin_install("p", None).unwrap();
    assert!(settings.plugin_installs().is_empty());
}

#[test]
fn a_failed_save_is_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("data");
    fs::write(&file, "in the way").unwrap();
    assert!(Settings::in_folder(&file).set_onboarded().is_err());
}

#[test]
fn writers_that_share_a_folder_lose_nothing() {
    const WRITES: usize = 25;
    let folder = tempfile::tempdir().unwrap();
    let write_all = |label: &str| {
        let (settings, recents) = (
            Settings::in_folder(folder.path()),
            Recents::in_folder(folder.path()),
        );
        for index in 0..WRITES {
            let id = format!("{label}-{index}");
            settings
                .set_plugin_approval(&id, Some(&approval("/p")))
                .unwrap();
            recents.touch(Path::new(&format!("/nowhere/{id}.uncut")), &id);
        }
    };
    thread::scope(|scope| {
        scope.spawn(|| write_all("a"));
        scope.spawn(|| write_all("b"));
    });
    let settings = Settings::in_folder(folder.path());
    assert_eq!(settings.plugin_approvals().len(), 2 * WRITES);
    let recents = fs::read_to_string(folder.path().join("recents.json")).unwrap();
    assert_eq!(recents.matches("openedAt").count(), 20);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
}

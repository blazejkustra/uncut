//! Installing, replacing and removing plugins.

mod support;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use support::{Home, allow, call, find, is_alive, is_gone, until};
use uncut_plugins::{PluginError, PluginReason, Plugins};
use uncut_protocol::{InstallPlugin, PluginOriginKind, PluginStatus};

const FAKE: &str = "fake.capture";

fn from(source: impl AsRef<Path>) -> InstallPlugin {
    InstallPlugin {
        source: source.as_ref().display().to_string(),
        git_ref: None,
        replace_bundled: None,
    }
}

fn from_git(folder: &Path, git_ref: Option<&str>) -> InstallPlugin {
    InstallPlugin {
        source: format!("file://{}", folder.display()),
        git_ref: git_ref.map(Into::into),
        replace_bundled: None,
    }
}

async fn refused(plugins: &Plugins, asked: InstallPlugin) -> PluginError {
    plugins.install(asked).await.unwrap_err()
}

fn names_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort_unstable();
    names
}

fn settings(home: &Home) -> Value {
    let settings = fs::read_to_string(home.data().join("settings.json")).unwrap();
    serde_json::from_str(&settings).unwrap()
}

fn git(folder: &Path, arguments: &[&str]) -> String {
    let run = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(arguments)
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8(run.stdout).unwrap().trim().to_string()
}

fn commit_all(folder: &Path, message: &str) -> String {
    git(folder, &["add", "."]);
    git(folder, &["commit", "-q", "-m", message]);
    git(folder, &["rev-parse", "HEAD"])
}

fn repository_of(home: &Home, name: &str, changes: Value) -> PathBuf {
    let folder = home.fake(name, changes);
    git(&folder, &["init", "-q"]);
    folder
}

#[tokio::test]
async fn a_folder_is_copied_and_needs_the_users_word() {
    let home = Home::new();
    let source = home.fake("source", json!({}));
    fs::create_dir(source.join("lib")).unwrap();
    fs::write(source.join("lib/a.txt"), "a").unwrap();
    symlink("lib/a.txt", source.join("link.txt")).unwrap();
    fs::create_dir(source.join(".git")).unwrap();
    fs::write(source.join(".git/HEAD"), "ref").unwrap();
    let plugins = home.plugins();
    let done = plugins.install(from(&source)).await.unwrap();
    let copy = home.installed().join(FAKE);
    assert_eq!(done.id, FAKE);
    assert_eq!(
        names_in(&copy),
        ["lib", "link.txt", "server.ts", "uncut.module.json"]
    );
    assert_eq!(fs::read_to_string(copy.join("link.txt")).unwrap(), "a");
    let row = find(&done.plugins, FAKE);
    assert_eq!(row.status, PluginStatus::NeedsApproval);
    assert_eq!(row.removable, Some(true));
    let origin = row.origin.as_ref().unwrap();
    assert_eq!(origin.kind, PluginOriginKind::Folder);
    assert_eq!(origin.source, source.display().to_string());
    assert_eq!(
        names_in(&home.installed()),
        [FAKE],
        "nothing is left beside it"
    );
}

#[tokio::test]
async fn a_new_copy_has_to_be_allowed_again_and_the_old_one_stops() {
    let home = Home::new();
    let source = home.fake("source", json!({}));
    let plugins = home.plugins();
    plugins.install(from(&source)).await.unwrap();
    allow(&plugins, FAKE).await;
    call(&plugins, "fake_echo", json!({})).await;
    let process = home.logged()[0]["pid"].as_i64().unwrap();
    assert!(is_alive(process));
    fs::write(source.join("version.txt"), "new").unwrap();
    let again = plugins.install(from(&source)).await.unwrap();
    assert_eq!(
        find(&again.plugins, FAKE).status,
        PluginStatus::NeedsApproval
    );
    assert!(is_gone(process).await);
    assert!(settings(&home)["pluginApprovals"].get(FAKE).is_none());
    assert!(home.installed().join(FAKE).join("version.txt").exists());
    assert!(call(&plugins, "fake_echo", json!({})).await.is_error);
}

/// An Uncut that ends between the two would otherwise run the new copy under the old approval.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn the_old_approval_is_gone_before_the_new_copy_is_there() {
    let home = Home::new();
    let source = home.fake("source", json!({}));
    let plugins = home.plugins();
    plugins.install(from(&source)).await.unwrap();
    allow(&plugins, FAKE).await;
    let copy = home.installed().join(FAKE);
    let flag = |flag: &str| {
        let mut command = Command::new("/usr/bin/chflags");
        assert!(command.arg(flag).arg(&copy).status().unwrap().success());
    };
    flag("uchg");
    let error = refused(&plugins, from(&source)).await;
    flag("nouchg");
    assert_eq!(error.reason, PluginReason::Io, "{error}");
    assert!(settings(&home)["pluginApprovals"].get(FAKE).is_none());
}

#[tokio::test]
async fn what_is_no_plugin_is_refused_and_leaves_nothing() {
    let home = Home::new();
    home.fake(
        "bundled/whisper",
        json!({ "id": "whisper.transcribe", "name": "Whisper (on this Mac)", "agentTools": [] }),
    );
    let plugins = home.plugins();
    let fake = |name: &str, changes: Value| home.fake(&format!("sources/{name}"), changes);

    let empty = home.root.join("empty");
    fs::create_dir(&empty).unwrap();
    let not_json = fake("not-json", json!({}));
    fs::write(not_json.join(support::MANIFEST), "{").unwrap();
    let out = fake("out", json!({ "id": "out.link" }));
    fs::write(home.root.join("secret.txt"), "s").unwrap();
    symlink("../../secret.txt", out.join("secret.txt")).unwrap();
    let absolute = fake("absolute", json!({ "id": "abs.link" }));
    symlink(absolute.join("server.ts"), absolute.join("abs.ts")).unwrap();
    let dangling = fake("dangling", json!({ "id": "dangling.link" }));
    symlink("nowhere", dangling.join("gone")).unwrap();
    let pipe = fake("pipe", json!({ "id": "fifo.plugin" }));
    assert!(
        Command::new("mkfifo")
            .arg(pipe.join("pipe"))
            .status()
            .unwrap()
            .success()
    );
    let big = fake("big", json!({ "id": "big.plugin" }));
    let model = fs::File::create(big.join("model.bin")).unwrap();
    model.set_len(51 * 1024 * 1024).unwrap();

    let cases = [
        (
            empty,
            "There's no uncut.module.json at the top of that folder",
        ),
        (home.root.join("missing"), "There's no folder at"),
        (PathBuf::from("relative/folder"), "full path"),
        (PathBuf::from("ext::sh -c touch% /tmp/pwned"), "not ext"),
        (PathBuf::from("http://example.invalid/x.git"), "not http"),
        (PathBuf::new(), "Choose a folder"),
        (not_json, "isn't valid JSON"),
        (
            fake("newer", json!({ "apiVersion": "uncut.module/2" })),
            "newer than this Uncut understands",
        ),
        (
            fake("builtin", json!({ "id": "transition.crossfade" })),
            "belongs to a built-in module",
        ),
        (
            fake("html", json!({ "runtime": { "type": "html" } })),
            "only \"process\" and \"data\" plugins",
        ),
        (out, "secret.txt is a link to something outside"),
        (absolute, "abs.ts is a link to something outside"),
        (dangling, "gone is a link"),
        (pipe, "pipe isn't a regular file"),
        (big, "bigger than 50 MB"),
    ];
    for (source, reason) in cases {
        let error = refused(&plugins, from(&source)).await;
        assert_eq!(error.reason, PluginReason::Invalid, "{error}");
        assert!(error.message.contains(reason), "{error}, and not {reason}");
    }
    let whisper = fake("whisper", json!({ "id": "whisper.transcribe" }));
    let error = refused(&plugins, from(&whisper)).await;
    assert_eq!(error.reason, PluginReason::ReplacesBundled);
    assert!(
        error
            .message
            .contains("like Whisper (on this Mac), which ships with Uncut"),
        "{error}"
    );
    assert!(names_in(&home.installed()).is_empty());

    let on_purpose = InstallPlugin {
        replace_bundled: Some(true),
        ..from(&whisper)
    };
    assert_eq!(
        plugins.install(on_purpose).await.unwrap().id,
        "whisper.transcribe"
    );
    let own = home.installed().join("whisper.transcribe");
    let error = refused(&plugins, from(own)).await;
    assert!(
        error.message.contains("already in Uncut's plugins folder"),
        "{error}"
    );
}

#[tokio::test]
async fn a_repository_is_cloned_at_a_branch_or_tag() {
    let home = Home::new();
    let work = repository_of(&home, "work", json!({}));
    let first = commit_all(&work, "one");
    git(&work, &["tag", "v1"]);
    fs::write(work.join("extra.txt"), "two").unwrap();
    let second = commit_all(&work, "two");
    let plugins = home.plugins();
    let head = plugins.install(from_git(&work, None)).await.unwrap();
    let origin = find(&head.plugins, FAKE).origin.clone().unwrap();
    assert_eq!(
        (origin.kind, origin.commit),
        (PluginOriginKind::Git, Some(second))
    );
    let copy = home.installed().join(FAKE);
    assert!(copy.join("extra.txt").exists() && !copy.join(".git").exists());
    let tagged = plugins.install(from_git(&work, Some("v1"))).await.unwrap();
    let origin = find(&tagged.plugins, FAKE).origin.clone().unwrap();
    assert_eq!(
        (origin.git_ref.as_deref(), origin.commit),
        (Some("v1"), Some(first))
    );
    assert!(!copy.join("extra.txt").exists());

    let error = refused(&plugins, from_git(&work, Some("nope"))).await;
    assert_eq!(error.reason, PluginReason::Io);
    assert!(error.message.contains("at nope: "), "{error}");
    let error = refused(&plugins, from_git(&home.root.join("missing.git"), None)).await;
    assert!(
        error.message.starts_with("Couldn't clone file://"),
        "{error}"
    );
    for bad in ["-u", "--upload-pack=x", "a..b", "a b", "x/"] {
        let error = refused(&plugins, from_git(&work, Some(bad))).await;
        assert!(
            error.message.contains("isn't a branch or tag"),
            "{bad}: {error}"
        );
    }
    let plain = home.root.join("plain");
    fs::create_dir(&plain).unwrap();
    git(&plain, &["init", "-q"]);
    fs::write(plain.join("README"), "x").unwrap();
    commit_all(&plain, "x");
    let error = refused(&plugins, from_git(&plain, None)).await;
    assert!(
        error
            .message
            .contains("no uncut.module.json at the top of that repository"),
        "{error}"
    );
}

/// The hooks and settings of whoever wrote the repository, or of the user, never run a program.
#[tokio::test]
async fn cloning_runs_nothing_of_the_repository() {
    let home = Home::new();
    let work = repository_of(&home, "work", json!({}));
    let proof = home.root.join("proof");
    fs::write(work.join(".gitattributes"), "*.ts filter=evil\n").unwrap();
    commit_all(&work, "one");
    let own = home.root.join("home");
    fs::create_dir(&own).unwrap();
    let evil = format!("[filter \"evil\"]\n\tsmudge = touch {}\n", proof.display());
    fs::write(own.join(".gitconfig"), evil).unwrap();
    let mut variables = support::basic_variables();
    variables.retain(|(name, _)| name != "HOME");
    variables.push(("HOME".into(), own.into()));
    variables.push(("GIT_SSH_COMMAND".into(), "touch".into()));
    let plugins = Plugins::new(home.start_with(variables));
    plugins.install(from_git(&work, None)).await.unwrap();
    assert!(!proof.exists());
}

/// Names only: no value of a variable is read here.
#[tokio::test]
async fn git_gets_the_variables_it_needs_and_no_others() {
    let home = Home::new();
    let programs = home.root.join("bin");
    fs::create_dir(&programs).unwrap();
    let list = "#!/bin/sh\n/usr/bin/env | /usr/bin/sed 's/=.*//' > \"$HOME/names\"\nexit 1\n";
    support::write_program(&programs.join("git"), list);
    let plugins = Plugins::new(home.start_with(vec![
        ("PATH".into(), programs.into()),
        ("HOME".into(), home.root.clone().into()),
        ("OPENAI_API_KEY".into(), "x".into()),
    ]));
    refused(&plugins, from_git(&home.root, None)).await;
    let names = fs::read_to_string(home.root.join("names")).unwrap();
    let of_the_shell = ["PWD", "OLDPWD", "SHLVL", "_", "__CF_USER_TEXT_ENCODING"];
    let mut names: Vec<_> = names
        .lines()
        .filter(|name| !of_the_shell.contains(name))
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "GIT_ALLOW_PROTOCOL",
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_NOSYSTEM",
            "GIT_SSH_COMMAND",
            "GIT_TERMINAL_PROMPT",
            "HOME",
            "LANG",
            "LC_ALL",
            "PATH",
        ]
    );
}

#[tokio::test]
async fn without_git_a_sentence_says_so() {
    let home = Home::new();
    let plugins = Plugins::new(home.start_with(vec![("PATH".into(), home.root.clone().into())]));
    let error = refused(&plugins, from_git(&home.root, None)).await;
    assert!(
        error.message.contains("needs git, which isn't installed"),
        "{error}"
    );
}

#[tokio::test]
async fn only_what_uncut_installed_is_removed() {
    let home = Home::new();
    let own = home.fake("dev/own", json!({ "id": "dev.plugin", "agentTools": [] }));
    home.fake(
        "bundled/shipped",
        json!({ "id": "shipped.tool", "agentTools": [] }),
    );
    let source = home.fake("source", json!({}));
    let plugins = home.plugins();
    plugins.install(from(&source)).await.unwrap();
    allow(&plugins, FAKE).await;
    let after = plugins.uninstall(FAKE).await.unwrap();
    assert!(after.iter().all(|plugin| plugin.id != FAKE));
    assert!(names_in(&home.installed()).is_empty());
    let settings = settings(&home);
    assert!(settings["pluginApprovals"].get(FAKE).is_none());
    assert!(settings["pluginInstalls"].get(FAKE).is_none());
    let reasons = [
        ("dev.plugin", PluginReason::NotRemovable),
        ("shipped.tool", PluginReason::Bundled),
        ("no.such", PluginReason::UnknownPlugin),
    ];
    for (id, reason) in reasons {
        assert_eq!(
            plugins.uninstall(id).await.unwrap_err().reason,
            reason,
            "{id}"
        );
    }
    assert!(own.join(support::MANIFEST).exists());
}

/// A link in the plugins folder is the user's own, and what it leads to stays.
#[tokio::test]
async fn a_linked_folder_is_not_emptied() {
    let home = Home::new();
    let elsewhere = home.fake("elsewhere", json!({}));
    fs::create_dir_all(home.installed()).unwrap();
    symlink(&elsewhere, home.installed().join(FAKE)).unwrap();
    let plugins = home.plugins();
    let _ = plugins.uninstall(FAKE).await;
    assert!(elsewhere.join("server.ts").exists());
}

#[tokio::test]
async fn an_approval_that_cant_be_taken_back_stops_the_install() {
    let home = Home::new();
    let source = home.fake("source", json!({}));
    let plugins = home.plugins();
    plugins.install(from(&source)).await.unwrap();
    allow(&plugins, FAKE).await;
    fs::write(source.join("version.txt"), "new").unwrap();
    let rights = |mode| fs::set_permissions(home.data(), fs::Permissions::from_mode(mode)).unwrap();
    rights(0o555);
    let error = refused(&plugins, from(&source)).await;
    rights(0o755);
    assert_eq!(error.reason, PluginReason::Io);
    assert!(error.message.contains("wasn't installed"), "{error}");
    assert!(!home.installed().join(FAKE).join("version.txt").exists());
    let list = plugins.list().await;
    assert_eq!(
        find(&list, FAKE).status,
        PluginStatus::Ready,
        "the old copy keeps its approval"
    );
    assert_eq!(names_in(&home.installed()), [FAKE]);
}

#[tokio::test]
async fn what_an_interrupted_install_left_is_swept() {
    let home = Home::new();
    for name in [".old-abc123", ".install-0f0f0f", ".remove-123abc", ".keep"] {
        fs::create_dir_all(home.installed().join(name).join("x")).unwrap();
    }
    home.plugins().list().await;
    assert!(until(|| names_in(&home.installed()) == [".keep"]).await);
}

#[tokio::test]
async fn a_plugin_of_the_catalog_is_turned_on_and_off() {
    let home = Home::new();
    home.fake("catalog/fake", json!({}));
    home.fake("catalog/_template", json!({ "id": "example.template" }));
    let plugins = home.plugins();
    let shown = plugins.catalog().await;
    assert_eq!(shown.plugins.len(), 1, "templates aren't offered");
    assert!(!shown.plugins[0].enabled);
    assert!(shown.plugins[0].asks.as_ref().unwrap()[0].contains("with your rights"));

    let on = plugins.enable(FAKE).await.unwrap();
    assert_eq!(find(&on.plugins, FAKE).status, PluginStatus::NeedsApproval);
    let entry = plugins.catalog().await.plugins.remove(0);
    assert_eq!(
        (entry.enabled, entry.status),
        (true, Some(PluginStatus::NeedsApproval))
    );
    allow(&plugins, FAKE).await;
    let entry = plugins.catalog().await.plugins.remove(0);
    assert_eq!(entry.status, Some(PluginStatus::Ready));

    plugins.disable(FAKE).await.unwrap();
    assert!(names_in(&home.installed()).is_empty());
    assert!(!plugins.catalog().await.plugins[0].enabled);
    assert_eq!(
        plugins.enable("no.such").await.unwrap_err().reason,
        PluginReason::UnknownPlugin
    );

    let source = home.fake("source", json!({}));
    plugins.install(from(&source)).await.unwrap();
    assert!(
        !plugins.catalog().await.plugins[0].enabled,
        "another copy of the same id isn't the catalog's"
    );
    assert_eq!(
        plugins.disable(FAKE).await.unwrap_err().reason,
        PluginReason::NotRemovable
    );
}

#[tokio::test]
async fn the_plugins_inside_the_program_can_be_turned_on() {
    let home = Home::new();
    let mut start = home.start();
    start.places.catalog = None;
    let plugins = Plugins::new(start);
    let on = plugins.enable("uncut.link-import").await.unwrap();
    assert_eq!(
        find(&on.plugins, "uncut.link-import")
            .origin
            .as_ref()
            .unwrap()
            .kind,
        PluginOriginKind::Catalog
    );
    let copy = home.installed().join("uncut.link-import");
    let same = support::repository("plugins/catalog/uncut-link-import/server.ts");
    assert_eq!(
        fs::read(copy.join("server.ts")).unwrap(),
        fs::read(same).unwrap()
    );
}

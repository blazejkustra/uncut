//! Folders of plugins, made of the TypeScript app's fake plugin.
#![allow(dead_code)]

pub mod bench;
pub mod service;

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;
use uncut_plugins::{Call, OwnCall, Places, PluginResult, Plugins, Reserved, Start};
use uncut_protocol::{ApprovePlugin, PluginInfo, PluginStatus};

pub const MANIFEST: &str = "uncut.module.json";

/// The data folder of one Uncut, with folders for the plugins of the test.
pub struct Home {
    _folder: TempDir,
    pub root: PathBuf,
}

impl Home {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for name in ["dev", "bundled", "catalog", "data"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        Self {
            _folder: folder,
            root,
        }
    }

    pub fn data(&self) -> PathBuf {
        self.root.join("data")
    }

    pub fn installed(&self) -> PathBuf {
        self.data().join("plugins")
    }

    pub fn log(&self) -> PathBuf {
        self.root.join("log")
    }

    /// The lines that the fake plugins wrote.
    pub fn logged(&self) -> Vec<Value> {
        let log = fs::read_to_string(self.log()).unwrap_or_default();
        log.lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    pub fn start(&self) -> Start {
        let mut variables = vec![("FAKE_PLUGIN_LOG".to_string(), self.log().into())];
        variables.extend(basic_variables());
        self.start_with(variables)
    }

    pub fn start_with(&self, variables: Vec<(String, OsString)>) -> Start {
        Start {
            data_folder: self.data(),
            places: Places {
                extra: vec![self.root.join("dev")],
                bundled: Some(self.root.join("bundled")),
                catalog: Some(self.root.join("catalog")),
            },
            reserved: Reserved {
                modules: ["transition.crossfade", "move.fade", "text.title"]
                    .map(String::from)
                    .into(),
                is_tool: Some(|name| name == "project_read"),
            },
            variables: Arc::new(move || {
                let variables = variables.clone();
                Box::pin(async move { variables })
            }),
            skills_off: Vec::new(),
        }
    }

    pub fn plugins(&self) -> Arc<Plugins> {
        Arc::new(Plugins::new(self.start()))
    }

    /// The fake plugin with its manifest changed, in `place/folder`.
    pub fn fake(&self, folder: &str, changes: Value) -> PathBuf {
        let folder = self.root.join(folder);
        fs::create_dir_all(&folder).unwrap();
        fs::copy(
            repository("native-app/judge/fakes/fake-plugin/server.ts"),
            folder.join("server.ts"),
        )
        .unwrap();
        write_manifest(&folder, &changed(fake_manifest(), changes));
        folder
    }
}

pub fn repository(path: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    root.canonicalize().unwrap().join(path)
}

pub fn basic_variables() -> Vec<(String, OsString)> {
    let names = ["PATH", "HOME", "TMPDIR"];
    let set = names.map(|name| Some((name.to_string(), std::env::var_os(name)?)));
    set.into_iter().flatten().collect()
}

pub fn fake_manifest() -> Value {
    let manifest =
        fs::read_to_string(repository("native-app/judge/fakes/fake-plugin").join(MANIFEST));
    serde_json::from_str(&manifest.unwrap()).unwrap()
}

/// The fields of `changes` in place of the manifest's own. A null takes one out.
pub fn changed(mut manifest: Value, changes: Value) -> Value {
    let fields = manifest.as_object_mut().unwrap();
    for (key, value) in changes.as_object().unwrap() {
        if value.is_null() {
            fields.shift_remove(key);
        } else {
            fields.insert(key.clone(), value.clone());
        }
    }
    manifest
}

pub fn write_manifest(folder: &Path, manifest: &Value) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join(MANIFEST), manifest.to_string()).unwrap();
}

pub fn write_program(file: &Path, text: &str) {
    fs::write(file, text).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

pub fn tool(name: &str) -> Value {
    json!({ "name": name, "description": format!("The fake's {name}."), "inputSchema": { "type": "object" } })
}

pub fn find<'a>(plugins: &'a [PluginInfo], id: &str) -> &'a PluginInfo {
    let mut plugins = plugins.iter();
    plugins.find(|plugin| plugin.id == id).unwrap()
}

pub fn as_shown(plugin: &PluginInfo) -> ApprovePlugin {
    ApprovePlugin {
        id: plugin.id.clone(),
        dir: plugin.dir.clone(),
        capabilities: plugin.capabilities.clone(),
        skills: plugin.skills_hash.clone(),
        fingerprint: plugin.fingerprint.clone(),
    }
}

/// What the user does after reading what a plugin asks for.
pub async fn allow(plugins: &Plugins, id: &str) {
    let shown = as_shown(find(&plugins.list().await, id));
    let after = plugins.approve(&shown).await.unwrap();
    assert_eq!(find(&after, id).status, PluginStatus::Ready);
}

pub async fn call(plugins: &Plugins, tool: &str, arguments: Value) -> PluginResult {
    let call = Call {
        tool: tool.into(),
        arguments,
        ..Call::default()
    };
    plugins.call_tool(call, None).await.unwrap().result
}

pub async fn call_own(plugins: &Plugins, id: &str, call: Call) -> PluginResult {
    let own = OwnCall {
        call,
        project: None,
    };
    plugins.call_plugin(id, own).await
}

pub fn is_alive(process: i64) -> bool {
    let process = rustix::process::Pid::from_raw(process as i32).unwrap();
    rustix::process::test_kill_process(process).is_ok()
}

pub async fn is_gone(process: i64) -> bool {
    until(|| !is_alive(process)).await
}

pub async fn until(is_so: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if is_so() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

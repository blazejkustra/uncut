use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uncut_compat::json::{self, Object};
use uncut_compat::trouble;
use uncut_model::file_text;

use crate::atomic::write_atomic;
use crate::file_lock::FileLock;

const APPROVALS: &str = "pluginApprovals";
const INSTALLS: &str = "pluginInstalls";

/// What the user allowed a plugin: this folder, started like this, with these capabilities.
/// Anything else needs allowing again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginApproval {
    pub dir: String,
    pub version: String,
    pub command: String,
    pub args: Vec<String>,
    pub capabilities: Vec<String>,
    /// A hash of the skills it had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<String>,
    pub approved_at: String,
}

/// Where an installed plugin came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInstall {
    pub dir: String,
    pub source: String,
    pub kind: InstallKind,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub installed_at: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallKind {
    Folder,
    Git,
    /// Ships with Uncut and was turned on by the user.
    Catalog,
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl SettingsError {
    /// The end of a sentence for the user.
    pub fn reason(&self) -> String {
        match self {
            Self::Io(error) => trouble::reason(error),
            Self::Json(_) => "the settings file is damaged".to_owned(),
        }
    }

    /// A whole sentence for the user.
    pub fn sentence(&self) -> String {
        format!("The settings couldn't be saved: {}.", self.reason())
    }
}

/// The app's settings, in a file that every running Uncut shares. Each read reads the file. A file
/// that can't be read means the defaults, and keys this version doesn't know are kept.
#[derive(Clone, Debug)]
pub struct Settings {
    file: PathBuf,
}

impl Settings {
    pub fn in_folder(data_folder: &Path) -> Self {
        Self {
            file: data_folder.join("settings.json"),
        }
    }

    pub fn is_onboarded(&self) -> bool {
        self.read().get("onboarded") == Some(&Value::Bool(true))
    }

    pub fn set_onboarded(&self) -> Result<(), SettingsError> {
        self.set("onboarded", true.into())
    }

    /// True once in the life of this data folder, for something that is done a single time.
    pub fn is_first(&self, what: &str) -> bool {
        if self.read().contains_key(what) {
            return false;
        }
        let mut is_first = false;
        let kept = self.update(|settings| {
            is_first = !settings.contains_key(what);
            json::insert(settings, what, true.into());
        });
        kept.is_ok() && is_first
    }

    /// The speech model for transcripts.
    pub fn whisper_model(&self) -> Option<String> {
        Some(self.read().get("whisperModel")?.as_str()?.to_string())
    }

    pub fn set_whisper_model(&self, id: &str) -> Result<(), SettingsError> {
        self.set("whisperModel", id.into())
    }

    /// The user's own choice. None: never asked.
    pub fn telemetry_enabled(&self) -> Option<bool> {
        self.read().get("telemetry")?.get("enabled")?.as_bool()
    }

    /// Whether the user agreed to send reports of crashes.
    pub fn sends_crashes(&self) -> bool {
        let telemetry = self.read();
        let telemetry = telemetry.get("telemetry");
        telemetry.and_then(|it| it.get("crashes")) == Some(&Value::Bool(true))
    }

    /// None keeps what was chosen before.
    pub fn set_telemetry(
        &self,
        usage: Option<bool>,
        crashes: Option<bool>,
    ) -> Result<(), SettingsError> {
        self.update(|settings| {
            let chosen = settings.get("telemetry").and_then(Value::as_object);
            let mut chosen = chosen.cloned().unwrap_or_default();
            for (key, choice) in [("enabled", usage), ("crashes", crashes)] {
                if let Some(choice) = choice {
                    json::insert(&mut chosen, key, choice.into());
                }
            }
            json::insert(settings, "telemetry", chosen.into());
        })
    }

    pub fn plugin_approvals(&self) -> IndexMap<String, PluginApproval> {
        read_all(&self.read(), APPROVALS)
    }

    /// None takes the approval back.
    pub fn set_plugin_approval(
        &self,
        id: &str,
        approval: Option<&PluginApproval>,
    ) -> Result<(), SettingsError> {
        let approval = approval.map(serde_json::to_value).transpose()?;
        self.update(|settings| {
            let mut approvals = valid_entries::<PluginApproval>(settings, APPROVALS);
            set_entry(&mut approvals, id, approval);
            json::insert(settings, APPROVALS, approvals.into());
        })
    }

    pub fn plugin_installs(&self) -> IndexMap<String, PluginInstall> {
        read_all(&self.read(), INSTALLS)
    }

    /// Records an installed plugin, or forgets a removed one. Either way the user has to allow it
    /// again.
    pub fn set_plugin_install(
        &self,
        id: &str,
        install: Option<&PluginInstall>,
    ) -> Result<(), SettingsError> {
        let install = install.map(serde_json::to_value).transpose()?;
        self.update(|settings| {
            let mut installs = valid_entries::<PluginInstall>(settings, INSTALLS);
            set_entry(&mut installs, id, install);
            json::insert(settings, INSTALLS, installs.into());
            let mut approvals = valid_entries::<PluginApproval>(settings, APPROVALS);
            set_entry(&mut approvals, id, None);
            json::insert(settings, APPROVALS, approvals.into());
        })
    }

    fn read(&self) -> Object {
        let settings = fs::read_to_string(&self.file)
            .ok()
            .and_then(|text| json::parse(&text).ok());
        match settings {
            Some(Value::Object(settings)) => settings,
            _ => Object::new(),
        }
    }

    fn set(&self, key: &str, value: Value) -> Result<(), SettingsError> {
        self.update(|settings| json::insert(settings, key, value))
    }

    fn update(&self, change: impl FnOnce(&mut Object)) -> Result<(), SettingsError> {
        let _lock = FileLock::wait(&self.file);
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut settings = self.read();
        change(&mut settings);
        Ok(write_atomic(&self.file, &file_text(&settings.into()))?)
    }
}

fn valid_entries<T: DeserializeOwned>(settings: &Object, key: &str) -> Object {
    let entries = settings.get(key).and_then(Value::as_object);
    entries
        .into_iter()
        .flatten()
        .filter(|(_, entry)| T::deserialize(*entry).is_ok())
        .map(|(id, entry)| (id.clone(), entry.clone()))
        .collect()
}

fn read_all<T: DeserializeOwned>(settings: &Object, key: &str) -> IndexMap<String, T> {
    let entries = settings.get(key).and_then(Value::as_object);
    entries
        .into_iter()
        .flatten()
        .filter_map(|(id, entry)| Some((id.clone(), T::deserialize(entry).ok()?)))
        .collect()
}

fn set_entry(entries: &mut Object, id: &str, entry: Option<Value>) {
    match entry {
        Some(entry) => json::insert(entries, id, entry),
        None => {
            entries.shift_remove(id);
        }
    }
}

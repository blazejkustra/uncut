//! The parts of Claude Code's own settings that sign it in. The rest of the file is the user's and
//! stays out: hooks, rules and permissions don't apply in Uncut.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Map, Value};

use super::Variables;

const LARGEST: u64 = 1024 * 1024;
const COMMANDS: [&str; 5] = [
    "apiKeyHelper",
    "customHeadersHelper",
    "awsAuthRefresh",
    "awsCredentialExport",
    "gcpAuthRefresh",
];

/// Commands that print or refresh credentials, by the name of their setting.
#[derive(Clone, Default, PartialEq)]
pub struct SignInSettings(Map<String, Value>);

impl SignInSettings {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// These settings with Uncut's own over them, for a file only the user can read.
    pub fn with(&self, own: &Value) -> Value {
        let mut all = self.0.clone();
        let own = own.as_object().into_iter().flatten();
        all.extend(own.map(|(name, value)| (name.clone(), value.clone())));
        Value::Object(all)
    }
}

impl std::fmt::Debug for SignInSettings {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        to.debug_list().entries(self.0.keys()).finish()
    }
}

#[derive(Clone, Default)]
pub(super) struct FromUser {
    pub variables: Variables,
    pub commands: SignInSettings,
}

/// What was read last, read again only when the file has changed.
#[derive(Default)]
pub(super) struct UserSettings(Option<(Stamp, FromUser)>);

#[derive(PartialEq)]
struct Stamp {
    file: PathBuf,
    changed: Option<SystemTime>,
    size: u64,
}

impl UserSettings {
    /// Nothing when the file isn't there, is broken or is too large.
    pub fn read(&mut self, file: &Path) -> FromUser {
        let Ok(found) = fs::metadata(file) else {
            return FromUser::default();
        };
        if !found.is_file() || found.len() > LARGEST {
            return FromUser::default();
        }
        let stamp = Stamp {
            file: file.to_path_buf(),
            changed: found.modified().ok(),
            size: found.len(),
        };
        if let Some((known, settings)) = &self.0
            && *known == stamp
        {
            return settings.clone();
        }
        let settings = parse(file).unwrap_or_default();
        self.0 = Some((stamp, settings.clone()));
        settings
    }
}

fn parse(file: &Path) -> Option<FromUser> {
    let all: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let variables = all
        .get("env")
        .and_then(Value::as_object)
        .into_iter()
        .flatten();
    let variables = variables.filter_map(|(name, value)| Some((name.as_str(), value.as_str()?)));
    let commands = COMMANDS.into_iter().filter_map(|name| {
        let command = all
            .get(name)?
            .as_str()
            .filter(|command| !command.is_empty())?;
        Some((name.to_string(), command.into()))
    });
    Some(FromUser {
        variables: Variables::from_iter(variables).sign_in(),
        commands: SignInSettings(commands.collect()),
    })
}

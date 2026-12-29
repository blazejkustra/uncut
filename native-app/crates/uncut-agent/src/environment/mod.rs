//! The environments of the programs around the agent. Claude Code and Codex get every way of
//! signing in that the user has set up, and no other key. Everything else gets no key at all.
//!
//! Values are kept in memory for the program they are for. Nothing here writes them anywhere, and
//! `Debug` shows names only.

mod codex;
mod names;
mod path;
mod settings;
mod shell;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::watch;

pub use settings::SignInSettings;

use names::{
    Cloud, cloud, is_a_key, is_for_network, is_for_plugins, is_of_claude_code, is_proxy,
    is_sign_in, may_sign_in,
};
use settings::UserSettings;

/// The shell itself is given up after 4 seconds.
const LONGEST_WAIT: Duration = Duration::from_secs(6);

/// Claude Code makes a conversation shorter 33,000 tokens below this.
const COMPACT_WINDOW: &str = "283000";
const COMMAND_OUTPUT: &str = "8000";

/// Variables by name.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Variables(BTreeMap<String, OsString>);

/// Where the key that Claude Code signs in with is seen, if it is one of `ANTHROPIC_API_KEY`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPlace {
    Environment,
    Settings,
}

pub struct Environment {
    own: Variables,
    version: String,
    shell: watch::Sender<Shell>,
    settings: Mutex<UserSettings>,
}

#[derive(Clone, Default)]
struct Shell {
    is_done: bool,
    /// The PATH to use instead of our own.
    path: Option<String>,
    sign_in: Variables,
    codex: Variables,
}

impl Variables {
    pub fn of_this_process() -> Self {
        let all = std::env::vars_os();
        Self(
            all.filter_map(|(name, value)| Some((name.into_string().ok()?, value)))
                .collect(),
        )
    }

    pub fn get(&self, name: &str) -> Option<&OsStr> {
        self.0.get(name).map(OsString::as_os_str)
    }

    /// The value when it is text that says something.
    pub fn text(&self, name: &str) -> Option<&str> {
        self.get(name)?.to_str().filter(|value| !value.is_empty())
    }

    pub fn set(&mut self, name: &str, value: impl Into<OsString>) {
        self.0.insert(name.to_string(), value.into());
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &OsStr)> {
        let all = self.0.iter();
        all.map(|(name, value)| (name.as_str(), value.as_os_str()))
    }

    fn only(&self, is_wanted: impl Fn(&str) -> bool) -> Self {
        let kept = self.0.iter().filter(|(name, _)| is_wanted(name));
        Self(
            kept.map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
        )
    }

    /// What could sign Claude Code in, and what leads it to the network.
    fn sign_in(&self) -> Self {
        let mut found = self.only(|name| may_sign_in(name) || is_for_network(name));
        found.0.retain(|_, value| !value.is_empty());
        found
    }

    fn add(&mut self, others: Self) {
        self.0.extend(others.0);
    }

    fn home(&self) -> PathBuf {
        let home = self.get("HOME").filter(|home| !home.is_empty());
        home.map(PathBuf::from)
            .or_else(std::env::home_dir)
            .unwrap_or_default()
    }
}

impl<N: Into<String>, V: Into<OsString>> FromIterator<(N, V)> for Variables {
    fn from_iter<I: IntoIterator<Item = (N, V)>>(all: I) -> Self {
        let all = all.into_iter();
        Self(
            all.map(|(name, value)| (name.into(), value.into()))
                .collect(),
        )
    }
}

impl fmt::Debug for Variables {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.debug_list().entries(self.0.keys()).finish()
    }
}

impl Environment {
    /// Knows only `own` until `ask_shell` has run.
    pub fn new(own: Variables, version: &str) -> Self {
        Self {
            own,
            version: version.to_string(),
            shell: watch::Sender::default(),
            settings: Mutex::default(),
        }
    }

    /// Asks the login shell for PATH and the sign-in variables: an app started from the Dock has
    /// neither. `UNCUT_SHELL_ENV=off` leaves it out.
    pub async fn ask_shell(&self) {
        let answer = match self.own.text("UNCUT_SHELL_ENV") {
            Some("off") => Shell::default(),
            _ => shell::ask(&self.own).await,
        };
        self.shell.send_replace(Shell {
            is_done: true,
            ..answer
        });
    }

    /// Waits for the login shell, but not for long.
    pub async fn ready(&self) {
        let mut shell = self.shell.subscribe();
        let answered = shell.wait_for(|shell| shell.is_done);
        let _ = tokio::time::timeout(LONGEST_WAIT, answered).await;
    }

    pub fn own(&self) -> &Variables {
        &self.own
    }

    /// `UNCUT_AGENT_DEBUG` is for one who looks into what the agents' programs do.
    pub fn logs_calls(&self) -> bool {
        let asked = self.own.text("UNCUT_AGENT_DEBUG");
        asked.is_some_and(|asked| !asked.is_empty())
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn path(&self) -> OsString {
        let shell = self.shell.borrow().path.clone();
        shell
            .map(OsString::from)
            .or_else(|| self.own.get("PATH").map(OsStr::to_os_string))
            .unwrap_or_default()
    }

    /// A program by its name on PATH.
    pub fn find_program(&self, name: &str) -> Option<PathBuf> {
        path::find(name, &self.path())
    }

    /// Where the user has Claude Code's settings, sign-in and skills.
    pub fn claude_folder(&self) -> PathBuf {
        let set = self
            .own
            .get("CLAUDE_CONFIG_DIR")
            .filter(|folder| !folder.is_empty());
        set.map(PathBuf::from)
            .unwrap_or_else(|| self.own.home().join(".claude"))
    }

    pub fn home(&self) -> PathBuf {
        self.own.home()
    }

    /// Without keys and other secrets.
    fn of_agent(&self) -> Variables {
        let of_codex = codex::named(&self.own);
        let mut kept = self.own.only(|name| {
            !is_a_key(name)
                && !is_sign_in(name)
                && !is_of_claude_code(name)
                && !of_codex.iter().any(|known| known == name)
        });
        if kept.get("PATH").is_some_and(|path| !path.is_empty())
            || self.shell.borrow().path.is_some()
        {
            kept.set("PATH", self.path());
        }
        kept
    }

    /// For every `claude` that Uncut starts. The settings of the user win over the variables, as
    /// they do in Claude Code itself.
    pub fn of_claude(&self) -> Variables {
        let mut sign_in = self.shell.borrow().sign_in.clone();
        sign_in.add(self.own.sign_in());
        sign_in.add(self.user_settings().variables);
        let is_dropped = |name: &str| {
            cloud(name).is_some()
                || name.starts_with("CLAUDE_AGENT_SDK_")
                || matches!(name, "NODE_OPTIONS" | "DEBUG")
        };
        let mut all = self.of_agent().only(|name| !is_dropped(name));
        all.add(of_the_clouds_in_use(&sign_in));
        all.set(
            "CLAUDE_AGENT_SDK_CLIENT_APP",
            format!("uncut/{}", self.version),
        );
        all
    }

    /// For the `claude` that edits the project. None of the user's own rules and memories.
    pub fn of_claude_session(&self) -> Variables {
        let mut all = self.of_claude();
        for (name, value) in [
            ("ENABLE_TOOL_SEARCH", "false"),
            ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
            ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
            ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", COMPACT_WINDOW),
            ("CLAUDE_CODE_DISABLE_BUNDLED_SKILLS", "1"),
            ("BASH_MAX_OUTPUT_LENGTH", COMMAND_OUTPUT),
        ] {
            all.set(name, value);
        }
        all
    }

    pub fn of_codex(&self) -> Variables {
        let mut all = self.of_agent().only(|name| name != "NODE_OPTIONS");
        all.add(self.shell.borrow().codex.clone());
        all.add(codex::sign_in(&self.own));
        all
    }

    /// A proxy's address stays behind when it has a user in it, who comes with a password.
    pub fn of_plugins(&self) -> Variables {
        let mut all = self.of_agent().only(is_for_plugins);
        all.0
            .retain(|name, value| !is_proxy(name) || !value.as_encoded_bytes().contains(&b'@'));
        all
    }

    /// Only whether there is a key, never which.
    pub fn key_place(&self) -> Option<KeyPlace> {
        const KEY: &str = "ANTHROPIC_API_KEY";
        if self.user_settings().variables.get(KEY).is_some() {
            return Some(KeyPlace::Settings);
        }
        let is_set = self.own.text(KEY).is_some() || self.shell.borrow().sign_in.get(KEY).is_some();
        is_set.then_some(KeyPlace::Environment)
    }

    /// The commands Claude Code signs in with. They are left out of its arguments, which everyone
    /// on the computer can read.
    pub fn sign_in_settings(&self) -> SignInSettings {
        self.user_settings().commands
    }

    fn user_settings(&self) -> settings::FromUser {
        let mut settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
        settings.read(&self.claude_folder().join("settings.json"))
    }
}

impl fmt::Debug for Environment {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.debug_struct("Environment")
            .field("own", &self.own)
            .finish_non_exhaustive()
    }
}

/// A cloud's credentials reach Claude Code only when it is set to use that cloud: many have those
/// of their day job in the shell.
fn of_the_clouds_in_use(sign_in: &Variables) -> Variables {
    let uses = |cloud: &str| {
        let switch = format!("CLAUDE_CODE_USE_{cloud}");
        let value = sign_in.text(&switch).unwrap_or("0");
        value != "0" && !value.eq_ignore_ascii_case("false")
    };
    let is_used = |cloud| match cloud {
        Cloud::Amazon => ["BEDROCK", "MANTLE", "ANTHROPIC_AWS"]
            .iter()
            .any(|it| uses(it)),
        Cloud::Google => ["VERTEX", "ANTHROPIC_GOOGLE_CLOUD"]
            .iter()
            .any(|it| uses(it)),
        Cloud::Microsoft => uses("FOUNDRY"),
    };
    sign_in
        .only(|name| is_sign_in(name) || is_for_network(name) || cloud(name).is_some_and(is_used))
}

/// Gives a program these variables and no others.
pub fn give(command: &mut tokio::process::Command, variables: &Variables) {
    command.env_clear();
    command.envs(variables.iter());
}

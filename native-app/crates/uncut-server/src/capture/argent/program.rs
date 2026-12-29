//! The user's own `argent`. Uncut asks it for its version and devices, to start one, to turn one, to
//! open an app and to record. It never stops Argent's server and never shuts a device down.

use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process_group};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uncut_agent::environment::{Environment, Variables};
use uncut_compat::text::first_units;
use uncut_compat::trouble;
use uncut_protocol::ARGENT_INSTALL;

use crate::plugins::Programs;

pub(super) const CANCELLED: &str = "it was cancelled";
const LONGEST_CALL: Duration = Duration::from_mins(2);
const LONGEST_VERSION: Duration = Duration::from_secs(15);
const LAST_WORDS: Duration = Duration::from_secs(2);
const MOST_OUTPUT: usize = 2_000_000;
/// The oldest with recordings that name their file.
const OLDEST: [u32; 3] = [0, 19, 0];
/// Where programs of Node are when the login shell doesn't say so, below the home folder.
const NODE_FOLDERS: [&str; 4] = [".volta/bin", ".bun/bin", ".local/bin", ".npm-global/bin"];
const USUAL_FOLDERS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

pub(super) struct Program {
    programs: Arc<Programs>,
}

struct Found {
    file: PathBuf,
    variables: Variables,
}

/// What is known of the installed Argent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Installed {
    pub is_there: bool,
    pub version: Option<String>,
    pub problem: Option<String>,
}

pub(super) struct Run<'a> {
    pub folder: &'a Path,
    pub longest: Duration,
    pub cancel: &'a CancellationToken,
}

struct Ended {
    status: ExitStatus,
    output: String,
    errors: String,
}

impl<'a> Run<'a> {
    pub fn new(folder: &'a Path, cancel: &'a CancellationToken) -> Self {
        Self {
            folder,
            longest: LONGEST_CALL,
            cancel,
        }
    }
}

impl Program {
    pub fn new(programs: Arc<Programs>) -> Self {
        Self { programs }
    }

    pub async fn installed(&self) -> Installed {
        let cancel = CancellationToken::new();
        let run = Run {
            longest: LONGEST_VERSION,
            ..Run::new(Path::new("/"), &cancel)
        };
        if self.find().await.is_none() {
            return Installed {
                problem: Some("Argent isn't installed.".to_owned()),
                ..Installed::default()
            };
        }
        let asked = self.run(&["--version"], run).await;
        let version = asked.as_ref().ok().and_then(|said| version_in(said));
        let problem = match (&asked, &version) {
            (Err(problem), _) => Some(format!("Argent didn't say its version: {problem}")),
            (Ok(_), None) => Some("Argent didn't say its version.".to_owned()),
            (Ok(_), Some(version)) if numbers_of(version) < OLDEST => {
                let [major, minor, patch] = OLDEST;
                Some(format!(
                    "Argent {version} is too old: recording needs {major}.{minor}.{patch} or newer. Update it with: {ARGENT_INSTALL}"
                ))
            }
            (Ok(_), Some(_)) => None,
        };
        Installed {
            is_there: true,
            version,
            problem,
        }
    }

    /// `argent run <tool>`, and what it answered.
    pub async fn tool(&self, tool: &str, asked: &Value, run: Run<'_>) -> Result<Value, String> {
        let asked = asked.to_string();
        let arguments = ["run", tool, "--args", &asked, "--json"];
        let said = self.run(&arguments, run).await;
        let said = said.map_err(|problem| format!("argent {tool} failed: {problem}"))?;
        serde_json::from_str(&said).map_err(|_| {
            let start = first_units(said.trim(), 200);
            format!("argent {tool} printed something that can't be read: {start}")
        })
    }

    /// What it printed, or its last line of trouble.
    pub async fn run(&self, arguments: &[&str], run: Run<'_>) -> Result<String, String> {
        let found = self.find().await;
        let found = found.ok_or_else(|| format!("it isn't installed ({ARGENT_INSTALL})"))?;
        if run.cancel.is_cancelled() {
            return Err(CANCELLED.to_owned());
        }
        let mut command = Command::new(&found.file);
        command
            .env_clear()
            .envs(found.variables.iter())
            .args(arguments)
            .current_dir(run.folder)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let mut child = command.spawn().map_err(|error| trouble::sentence(&error))?;
        let group = child.id().and_then(|id| Pid::from_raw(id.cast_signed()));
        let ended = tokio::select! {
            ended = follow(&mut child) => ended.map_err(|error| trouble::sentence(&error))?,
            () = run.cancel.cancelled() => {
                end(&mut child, group).await;
                return Err(CANCELLED.to_owned());
            }
            () = tokio::time::sleep(run.longest) => {
                end(&mut child, group).await;
                return Err(format!("it didn't answer within {} s", run.longest.as_secs()));
            }
        };
        if ended.status.success() {
            return Ok(ended.output);
        }
        let said = [&ended.errors, &ended.output];
        let mut lines = said.iter().filter_map(|text| text.trim().lines().last());
        let last = lines.find(|line| !line.trim().is_empty());
        Err(last.map_or_else(
            || ended.status.to_string(),
            |line| first_units(line, 400).to_string(),
        ))
    }

    /// Stops a recording without waiting for it, so that it also ends when Uncut does.
    pub fn stop_on_its_own(&self, device: &str, folder: &Path) {
        let Some(found) = self.find_now() else {
            return;
        };
        let asked = serde_json::json!({ "udid": device }).to_string();
        let mut command = std::process::Command::new(&found.file);
        command
            .env_clear()
            .envs(found.variables.iter())
            .args(["run", "screen-recording-stop", "--args", &asked, "--json"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if folder.is_dir() {
            command.current_dir(folder);
        }
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        if let Err(error) = command.spawn() {
            tracing::warn!("couldn't stop the recording of {device}: {error}");
        }
    }

    async fn find(&self) -> Option<Found> {
        self.programs.environment().await;
        self.find_now()
    }

    fn find_now(&self) -> Option<Found> {
        let environment = self.programs.known_environment();
        let file = find_argent(environment)?;
        let mut variables = environment.of_plugins();
        for (name, value) in environment.own().iter() {
            if name.starts_with("ARGENT_") || name.starts_with("FAKE_ARGENT_") {
                variables.set(name, value);
            }
        }
        let folder = file.parent()?;
        let path = environment.path();
        let folders = std::iter::once(folder.to_path_buf()).chain(std::env::split_paths(&path));
        if let Ok(path) = std::env::join_paths(folders) {
            variables.set("PATH", path);
        }
        Some(Found { file, variables })
    }
}

pub(crate) fn find_argent(environment: &Environment) -> Option<PathBuf> {
    let named = environment.own().get("ARGENT_BIN");
    match named.filter(|file| !file.is_empty()) {
        Some(file) => Some(PathBuf::from(file)).filter(|file| file.is_file()),
        None => environment
            .find_program("argent")
            .or_else(|| beside_a_node(&environment.home())),
    }
}

/// An app that was started from the Dock doesn't know what nvm and its like put on PATH.
fn beside_a_node(home: &Path) -> Option<PathBuf> {
    let versions = std::fs::read_dir(home.join(".nvm/versions/node"));
    let versions = versions.into_iter().flatten().flatten();
    let mut versions: Vec<_> = versions.map(|entry| entry.path()).collect();
    versions.sort_by_key(|folder| {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        std::cmp::Reverse(numbers_of(&name))
    });
    let versions = versions.into_iter().map(|folder| folder.join("bin"));
    let of_home = NODE_FOLDERS.iter().map(|folder| home.join(folder));
    let usual = USUAL_FOLDERS.iter().map(PathBuf::from);
    let mut files = versions
        .chain(of_home)
        .chain(usual)
        .map(|folder| folder.join("argent"));
    files.find(|file| file.is_file())
}

async fn follow(child: &mut Child) -> std::io::Result<Ended> {
    let output = tokio::spawn(read(child.stdout.take()));
    let errors = tokio::spawn(read(child.stderr.take()));
    let status = child.wait().await?;
    let rest = async |reading| match timeout(LAST_WORDS, reading).await {
        Ok(Ok(text)) => text,
        _ => String::new(),
    };
    Ok(Ended {
        status,
        output: rest(output).await,
        errors: rest(errors).await,
    })
}

async fn read(from: Option<impl AsyncRead + Unpin>) -> String {
    let mut text = Vec::new();
    if let Some(from) = from {
        let mut from = from.take(MOST_OUTPUT as u64);
        let _ = from.read_to_end(&mut text).await;
    }
    String::from_utf8_lossy(&text).into_owned()
}

async fn end(child: &mut Child, group: Option<Pid>) {
    let Some(group) = group else {
        return;
    };
    let _ = kill_process_group(group, Signal::TERM);
    if timeout(LAST_WORDS, child.wait()).await.is_err() {
        let _ = kill_process_group(group, Signal::KILL);
        let _ = child.wait().await;
    }
}

/// The first "1.2.3".
fn version_in(said: &str) -> Option<String> {
    let mut words = said.split(|sign: char| !sign.is_ascii_digit() && sign != '.');
    let is_version = |word: &&str| {
        let mut numbers = word.split('.');
        numbers.clone().count() == 3 && numbers.all(|number| number.parse::<u32>().is_ok())
    };
    words.find(is_version).map(str::to_owned)
}

fn numbers_of(version: &str) -> [u32; 3] {
    let mut numbers = version.trim_start_matches('v').split(['.', '-']);
    std::array::from_fn(|_| numbers.next().and_then(|it| it.parse().ok()).unwrap_or(0))
}

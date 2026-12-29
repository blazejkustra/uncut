//! Clones a repository without anything of the user's own git setup.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep_until};

use super::InstallError;
use super::files::bytes_below;
use crate::group::Group;
use uncut_compat::trouble;

pub const MOST_CLONE_BYTES: u64 = 200 * 1024 * 1024;
const LONGEST: Duration = Duration::from_secs(120);
/// Between two looks at the size of a clone.
const LOOK: Duration = Duration::from_millis(250);
/// Never `ext::` or `fd::`, which run commands.
const PROTOCOLS: &str = "file:https:ssh:git";

/// How git is started.
#[derive(Clone, Debug)]
pub struct Git {
    pub program: PathBuf,
    /// `PATH`, `HOME` and `SSH_AUTH_SOCK` are taken from it, and nothing else.
    pub variables: Vec<(String, OsString)>,
    pub most_bytes: u64,
}

enum Failure {
    TooBig,
    Said(String),
}

impl Git {
    pub fn new(program: PathBuf, variables: Vec<(String, OsString)>) -> Self {
        Self {
            program,
            variables,
            most_bytes: MOST_CLONE_BYTES,
        }
    }

    /// A shallow clone. Gives the commit.
    pub async fn clone(
        &self,
        address: &str,
        branch: Option<&str>,
        into: &Path,
    ) -> Result<String, InstallError> {
        let mut arguments: Vec<&OsStr> = ["clone", "--depth", "1", "--single-branch", "--no-tags"]
            .map(OsStr::new)
            .to_vec();
        if let Some(branch) = branch {
            arguments.extend([OsStr::new("--branch"), OsStr::new(branch)]);
        }
        arguments.extend([OsStr::new("--"), OsStr::new(address), into.as_os_str()]);
        let folder = std::env::temp_dir();
        let cloned = self.run(&arguments, &folder, Some(into)).await;
        cloned.map_err(|failure| match failure {
            Failure::TooBig => self.too_big(),
            Failure::Said(reason) => {
                let at = branch
                    .map(|branch| format!(" at {branch}"))
                    .unwrap_or_default();
                InstallError::io(format!("Couldn't clone {address}{at}: {reason}."))
            }
        })?;
        if bytes_below(into) > self.most_bytes {
            return Err(self.too_big());
        }
        let commit = self
            .run(&["rev-parse", "HEAD"].map(OsStr::new), into, None)
            .await;
        commit
            .map(|commit| commit.trim().to_string())
            .map_err(|_| InstallError::io("Couldn't read the commit that was cloned."))
    }

    fn too_big(&self) -> InstallError {
        InstallError::invalid(format!(
            "That repository is bigger than {} MB, so Uncut stopped cloning it.",
            (self.most_bytes as f64 / 1024.0 / 1024.0).round()
        ))
    }

    pub(crate) fn environment(&self) -> Vec<(String, OsString)> {
        let given = |name: &str| {
            let found = self.variables.iter().find(|(own, _)| own == name);
            found.map(|(_, value)| value.clone())
        };
        let mut all: Vec<_> = [
            ("LANG", "C"),
            ("LC_ALL", "C"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_ALLOW_PROTOCOL", PROTOCOLS),
            ("GIT_SSH_COMMAND", "ssh -o BatchMode=yes"),
        ]
        .map(|(name, value)| (name.to_string(), OsString::from(value)))
        .into();
        all.push((
            "PATH".to_string(),
            given("PATH").unwrap_or_else(|| "/usr/bin:/bin".into()),
        ));
        all.push((
            "HOME".to_string(),
            given("HOME").unwrap_or_else(|| std::env::temp_dir().into()),
        ));
        if let Some(socket) = given("SSH_AUTH_SOCK").filter(|socket| !socket.is_empty()) {
            all.push(("SSH_AUTH_SOCK".to_string(), socket));
        }
        all
    }

    /// What it printed. It is stopped when `watched` grows too big.
    async fn run(
        &self,
        arguments: &[&OsStr],
        folder: &Path,
        watched: Option<&Path>,
    ) -> Result<String, Failure> {
        let said = |error: io::Error| Failure::Said(trouble::reason(&error));
        let mut command = Command::new(&self.program);
        command
            .args(arguments)
            .current_dir(folder)
            .env_clear()
            .envs(self.environment())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut group = Group::start(&mut command).map_err(said)?;
        let child = group.child();
        let (Some(mut out), Some(mut errors)) = (child.stdout.take(), child.stderr.take()) else {
            return Err(Failure::Said("git has no output".to_string()));
        };
        let (mut answer, mut problem) = (Vec::new(), Vec::new());
        let ended = async {
            let (read, also_read) = tokio::join!(
                out.read_to_end(&mut answer),
                errors.read_to_end(&mut problem)
            );
            read.and(also_read)?;
            child.wait().await
        };
        let status = tokio::select! {
            status = ended => status.map_err(said)?,
            () = grown(watched, self.most_bytes) => return Err(Failure::TooBig),
            () = sleep_until(Instant::now() + LONGEST) => {
                let seconds = LONGEST.as_secs();
                return Err(Failure::Said(format!("it took longer than {seconds} s")));
            }
        };
        if status.success() {
            return Ok(String::from_utf8_lossy(&answer).into_owned());
        }
        let last = last_line(&problem).unwrap_or_default();
        tracing::warn!("git ended with {:?}: {last}", status.code());
        Err(Failure::Said(in_words(&last)))
    }
}

/// What git's last line means.
fn in_words(line: &str) -> String {
    let line = line.trim_end_matches('.');
    let has = |part: &str| line.contains(part);
    let words = match () {
        () if has("Could not resolve host") => "its server wasn't found. Check that you're online",
        () if has("Remote branch") => "it has no branch or tag with that name",
        () if has("could not read Username") || has("ot found") || has("does not exist") => {
            "there's no repository at that address, or it's private"
        }
        () if line.is_empty() => "git stopped without saying why",
        () => line,
    };
    words.to_string()
}

/// Ends when the folder has more than `most` bytes. Never without a folder.
async fn grown(folder: Option<&Path>, most: u64) {
    let Some(folder) = folder else {
        return std::future::pending().await;
    };
    let mut looks = interval(LOOK);
    looks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        looks.tick().await;
        let folder = folder.to_path_buf();
        let bytes = tokio::task::spawn_blocking(move || bytes_below(&folder)).await;
        if bytes.is_ok_and(|bytes| bytes > most) {
            return;
        }
    }
}

fn last_line(problem: &[u8]) -> Option<String> {
    let problem = String::from_utf8_lossy(problem);
    let mut lines = problem.trim().lines().rev();
    let line = lines.find(|line| !line.to_lowercase().starts_with("warning:"))?;
    let has_prefix = line.to_lowercase().starts_with("fatal:");
    let line = if has_prefix { &line[6..] } else { line };
    Some(line.trim().to_string()).filter(|line| !line.is_empty())
}

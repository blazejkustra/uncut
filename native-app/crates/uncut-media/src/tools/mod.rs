//! ffmpeg and ffprobe, as separate programs.

mod environment;
mod follow;
mod run;
mod stream;

use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

pub use environment::tool_environment;
pub use follow::{Ended, FollowError, Hold, Reins, follow};
pub(crate) use run::{Group, stop_tool};
pub use run::{Limits, Outcome, end_all_tools, run, stop_all_tools};
pub use stream::{Piece, ToolStream};

use crate::MediaError;

/// ffmpeg 7 writes where a track begins and ends in thousandths of a second unless it is told.
pub(crate) const AS_MP4: &str = "-movie_timescale 90000 -movflags +faststart -f mp4";

/// Files name other files, and ffmpeg follows them: a playlist or a concat list could make it fetch
/// from the network. Every input is limited to files and pipes (D219).
const LOCAL_ONLY: [&str; 2] = ["-protocol_whitelist", "file,pipe"];

/// How long a tool may take to say what it can do, and how much it may say.
const LIST_TIME: Duration = Duration::from_secs(10);
const LIST_BYTES: usize = 1 << 20;

/// Where people install tools, for an app whose `PATH` is the system's.
const USUAL_FOLDERS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// Where the media tools are. Either may be missing, and is looked for again each time it is
/// needed: people install them while the app runs. Clones find them together.
#[derive(Clone, Debug, Default)]
pub struct Tools(Arc<Places>);

#[derive(Debug, Default)]
struct Places {
    path: OsString,
    more: OnceLock<OsString>,
    ffmpeg: OnceLock<PathBuf>,
    ffprobe: OnceLock<PathBuf>,
}

impl Tools {
    pub fn new(ffmpeg: Option<PathBuf>, ffprobe: Option<PathBuf>) -> Self {
        let known = |tool: Option<PathBuf>| tool.map(OnceLock::from).unwrap_or_default();
        Self(Arc::new(Places {
            ffmpeg: known(ffmpeg),
            ffprobe: known(ffprobe),
            ..Places::default()
        }))
    }

    /// The first ones in the folders of `path`, a list like `PATH`.
    pub fn find_in(path: &OsStr) -> Self {
        Self(Arc::new(Places {
            path: path.to_owned(),
            ..Places::default()
        }))
    }

    /// Looks in the folders of another list too, after the first. Only the first call counts.
    pub fn look_in_too(&self, path: OsString) {
        let _ = self.0.more.set(path);
    }

    /// Every folder they are looked for in, for the `PATH` of our other programs.
    pub fn path(&self) -> OsString {
        let more = self.0.more.get().map(OsString::as_os_str);
        let lists = [Some(self.0.path.as_os_str()), more];
        let folders = lists.into_iter().flatten().flat_map(env::split_paths);
        env::join_paths(folders.filter(|folder| folder.is_absolute())).unwrap_or_default()
    }

    /// Another program of those folders.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        find(&self.path(), name)
    }

    fn known<'a>(&self, tool: &'a OnceLock<PathBuf>, name: &str) -> Option<&'a Path> {
        if tool.get().is_none() {
            tool.set(self.find(name)?).ok();
        }
        tool.get().map(PathBuf::as_path)
    }

    pub fn from_environment() -> Self {
        Self::find_in(&env::var_os("PATH").unwrap_or_default())
    }

    pub fn ffmpeg(&self) -> Result<&Path, MediaError> {
        self.known(&self.0.ffmpeg, "ffmpeg")
            .ok_or(MediaError::MissingTool("ffmpeg"))
    }

    pub fn ffprobe(&self) -> Result<&Path, MediaError> {
        self.known(&self.0.ffprobe, "ffprobe")
            .ok_or(MediaError::MissingTool("ffprobe"))
    }

    /// `ffmpeg` that reads `input` and nothing from a terminal, with bounded threads.
    pub(crate) fn ffmpeg_reading(&self, input: Input) -> Result<Command, MediaError> {
        let mut command = tool(self.ffmpeg()?);
        command.args(["-hide_banner", "-nostdin", "-nostats", "-y"]);
        command.args(["-filter_threads", "2", "-threads", "2"]);
        command.args(input.options).args(LOCAL_ONLY);
        command.arg("-i").arg(input.path);
        Ok(command)
    }

    /// `ffmpeg` with a second file to read.
    pub(crate) fn ffmpeg_reading_both(
        &self,
        first: Input,
        second: Input,
    ) -> Result<Command, MediaError> {
        let mut command = self.ffmpeg_reading(first)?;
        command.args(second.options).args(LOCAL_ONLY);
        command.arg("-i").arg(second.path);
        Ok(command)
    }

    /// Another program, which finds these same tools.
    pub fn other_program(&self, program: &Path) -> Result<Command, MediaError> {
        let folders = [self.ffmpeg(), self.ffprobe()].map(|tool| tool.ok()?.parent());
        let path = env::join_paths(folders.into_iter().flatten());
        let path = path.map_err(|error| MediaError::unsupported(error.to_string()))?;
        let mut command = tool(program);
        command.env("PATH", path);
        Ok(command)
    }

    /// `ffmpeg` that measures a file and says on its messages how far it is. The options go before
    /// the file.
    pub fn ffmpeg_measuring(&self, path: &Path, options: &[&str]) -> Result<Command, MediaError> {
        let input = Input::new(path)
            .with(["-progress", "pipe:2"])
            .with(options.iter().copied());
        self.ffmpeg_reading(input)
    }

    /// Whether `ffmpeg` names something in one of its lists, such as `-hwaccels`.
    pub fn ffmpeg_lists(&self, what: &str, name: &str) -> bool {
        let Ok(command) = self.ffmpeg_list(what) else {
            return false;
        };
        let listed = run(command, &Limits::new(LIST_TIME, LIST_BYTES)).success();
        let listed = String::from_utf8_lossy(&listed.unwrap_or_default()).into_owned();
        listed.lines().any(|line| line.trim() == name)
    }

    /// `ffmpeg` that is told its inputs one by one and writes a file, with bounded filter threads.
    pub(crate) fn ffmpeg_writing(&self) -> Result<Command, MediaError> {
        let mut command = tool(self.ffmpeg()?);
        command.args(["-hide_banner", "-nostdin", "-nostats", "-y"]);
        command.args(["-loglevel", "warning", "-filter_threads", "2"]);
        Ok(command)
    }

    /// `ffmpeg` that reads the files named in lists, one after the other.
    pub(crate) fn ffmpeg_joining(&self, lists: &[PathBuf]) -> Result<Command, MediaError> {
        let mut command = self.ffmpeg_writing()?;
        for list in lists {
            command.args(LOCAL_ONLY).args(["-f", "concat", "-i"]);
            command.arg(list);
        }
        Ok(command)
    }

    pub(crate) fn ffmpeg_list(&self, what: &str) -> Result<Command, MediaError> {
        let mut command = tool(self.ffmpeg()?);
        command.args(["-hide_banner", what]);
        Ok(command)
    }

    /// The one we use first, then every other one on this system.
    pub(crate) fn every_ffmpeg(&self) -> Vec<PathBuf> {
        let folders = env::var_os("PATH").unwrap_or_default();
        let folders = env::split_paths(&folders).chain(USUAL_FOLDERS.map(PathBuf::from));
        let others = folders.filter_map(|folder| find(folder.as_os_str(), "ffmpeg"));
        let mut all: Vec<PathBuf> = Vec::new();
        for path in self
            .ffmpeg()
            .ok()
            .map(Path::to_path_buf)
            .into_iter()
            .chain(others)
        {
            if !all.contains(&path) {
                all.push(path);
            }
        }
        all
    }

    /// Whether the help of `ffmpeg` about a topic has all these words. Each one is asked once.
    pub(crate) fn ffmpeg_explains(&self, topic: &'static str, words: &[&str]) -> bool {
        static KNOWN: Mutex<BTreeMap<(PathBuf, &str), String>> = Mutex::new(BTreeMap::new());
        let Ok(ffmpeg) = self.ffmpeg() else {
            return false;
        };
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        let help = known
            .entry((ffmpeg.to_path_buf(), topic))
            .or_insert_with(|| help(ffmpeg, topic));
        words.iter().all(|word| help.contains(word))
    }

    /// `ffprobe` with the options of an input before its path.
    pub(crate) fn ffprobe_reading(
        &self,
        options: &[&str],
        input: Input,
    ) -> Result<Command, MediaError> {
        let mut command = tool(self.ffprobe()?);
        command.args(["-v", "error"]).args(LOCAL_ONLY).args(options);
        command.args(input.options).arg("-i").arg(input.path);
        Ok(command)
    }
}

/// A file with the options that come before it.
pub(crate) struct Input {
    options: Vec<OsString>,
    path: PathBuf,
}

impl Input {
    pub fn new(path: &Path) -> Self {
        Self {
            options: Vec::new(),
            path: path.to_path_buf(),
        }
    }

    pub fn with(mut self, options: impl IntoIterator<Item = impl Into<OsString>>) -> Self {
        self.options.extend(options.into_iter().map(Into::into));
        self
    }
}

fn help(ffmpeg: &Path, topic: &str) -> String {
    let mut command = tool(ffmpeg);
    command.args(["-hide_banner", "-h", topic]);
    let said = run(command, &Limits::new(LIST_TIME, LIST_BYTES)).success();
    String::from_utf8_lossy(&said.unwrap_or_default()).into_owned()
}

fn tool(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.env_clear().envs(tool_environment(env::vars_os()));
    command
}

fn find(path: &OsStr, name: &str) -> Option<PathBuf> {
    env::split_paths(path)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(name))
        .find(|candidate| is_program(candidate))
}

fn is_program(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_input_is_limited_to_local_files() {
        let tools = Tools::new(Some("/x/ffmpeg".into()), Some("/x/ffprobe".into()));
        let input = || Input::new(Path::new("a.mp4")).with(["-ss", "2"]);
        for command in [
            tools.ffmpeg_reading(input()).unwrap(),
            tools.ffprobe_reading(&["-show_format"], input()).unwrap(),
        ] {
            let arguments: Vec<_> = command.get_args().collect();
            let position = |text: &str| arguments.iter().position(|a| *a == text);
            assert!(position("-protocol_whitelist") < position("-i"));
            assert_eq!(
                position("file,pipe"),
                position("-protocol_whitelist").map(|at| at + 1)
            );
        }
    }

    #[test]
    fn a_missing_tool_is_a_typed_error() {
        let tools = Tools::find_in(OsStr::new("/nowhere:relative"));
        assert_eq!(tools.ffmpeg(), Err(MediaError::MissingTool("ffmpeg")));
        assert_eq!(tools.ffprobe(), Err(MediaError::MissingTool("ffprobe")));
    }

    #[test]
    fn a_tool_that_is_installed_later_is_found() {
        let folder = tempfile::tempdir().unwrap();
        let tools = Tools::find_in(OsStr::new("/nowhere"));
        let clone = tools.clone();
        tools.look_in_too(folder.path().into());
        assert!(clone.ffmpeg().is_err());
        let program = folder.path().join("ffmpeg");
        std::fs::write(&program, "").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(clone.ffmpeg(), Ok(program.as_path()));
    }
}

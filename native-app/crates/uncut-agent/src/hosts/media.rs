use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio_util::sync::CancellationToken;
use uncut_model::{Media, MediaSource, Project, ProjectLut};
use uncut_protocol::{
    AddedSound, Answer, FailedFile, ImportedSubtitles, ImportedTimeline, SkippedFile,
};

/// Files for the project a turn works on, as an edit of that turn.
#[derive(Clone, Debug)]
pub struct ImportAsked {
    pub opening: u64,
    pub turn: String,
    pub paths: Vec<String>,
    /// For a single file.
    pub name: Option<String>,
    pub source: Option<MediaSource>,
    /// Files in the project's folder are named from there.
    pub is_relative: bool,
    /// Nothing is added once it is cancelled.
    pub work: CancellationToken,
}

/// What an import brought. The project is as the edit left it.
#[derive(Clone, Debug, Default)]
pub struct Arrived {
    /// None when nothing was added.
    pub edit: Option<(i64, Arc<Project>)>,
    pub media: Vec<Media>,
    pub subtitles: Vec<ImportedSubtitles>,
    pub luts: Vec<Arc<ProjectLut>>,
    pub timeline: Option<ImportedTimeline>,
    pub skipped: Vec<SkippedFile>,
    pub failed: Vec<FailedFile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reused {
    pub path: PathBuf,
    pub is_copy: bool,
}

#[derive(Clone, Debug)]
pub struct DownloadAsked {
    pub url: String,
    /// The project's.
    pub folder: PathBuf,
    /// What the file is called. The address says it otherwise.
    pub name: Option<String>,
    pub most_bytes: u64,
    pub work: CancellationToken,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Downloaded {
    pub path: PathBuf,
    pub bytes: u64,
    /// As the server called it, or the file's ending.
    pub kind: String,
    /// Where it came from after all redirects.
    pub url: String,
    /// The family of a font, which went to the project's fonts.
    pub family: Option<String>,
}

/// What is on screen in a file, in its seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Clips of the open project, and how many of them the footage index has read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Indexed {
    pub clips: usize,
    pub indexed: usize,
}

/// Brings files into a project. A refusal's message is for the agent.
pub trait MediaDesk: Send + Sync {
    fn import(&self, asked: ImportAsked) -> Answer<Arrived>;
    /// The file itself, or its copy in the project when it is another project's or a scratch file.
    fn reuse(&self, project: PathBuf, file: PathBuf) -> Answer<Reused>;
    fn download(&self, asked: DownloadAsked) -> Answer<Downloaded>;
    /// Puts a sound of the library into the project's folder. The project isn't changed.
    fn add_sound(&self, project: PathBuf, id: String) -> Answer<AddedSound>;
    /// Keeps what is on screen in a file for searches.
    fn describe(&self, file: PathBuf, moments: Vec<Moment>) -> Answer<()>;
    fn indexed(&self) -> Indexed;
    /// Reads the file itself to say whether it is a picture, a video or a sound.
    fn is_media(&self, file: &Path) -> bool;
}

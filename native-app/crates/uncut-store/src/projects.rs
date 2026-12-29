use std::collections::HashMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use uncut_compat::trouble;
use uncut_compat::{json, text};
use uncut_core::text::TEXT_LOOKS;
use uncut_model::{Canvas, JsonField, Modules, Problem, Project, file_text, validate_project};

use crate::error::{ProjectError, Reason};
use crate::handover::take_lock;
use crate::in_project::{LeadsOut, check_own_files, write_in_project};
use crate::open_project::OpenProject;
use crate::recents::Recents;

pub(crate) const PROJECT_FILE: &str = "project.json";
pub(crate) const CACHE: &str = ".cache";
/// In `.cache` of a project that takes the size and rate of its first video.
const MATCH_FIRST_CLIP: &str = "match-first-clip";
pub(crate) const MAX_NAME_LENGTH: usize = 100;
/// The history is this computer's own and isn't shared with the project.
const GITIGNORE: &str = ".cache/\nhistory.db\nhistory.db-wal\nhistory.db-shm\n";

/// Opens and creates project folders.
#[derive(Clone, Debug)]
pub struct Projects {
    modules: Arc<Modules>,
    recents: Recents,
    newest_shown: Arc<Mutex<HashMap<PathBuf, i64>>>,
    gives_way: bool,
}

#[derive(Clone, Debug)]
pub struct NewProject {
    pub parent: PathBuf,
    /// Of its folder, and of the project when it has no title.
    pub name: String,
    pub title: Option<String>,
    pub canvas: Canvas,
    pub matches_first_clip: bool,
}

impl NewProject {
    pub fn new(parent: impl Into<PathBuf>, name: impl Into<String>) -> Self {
        Self {
            parent: parent.into(),
            name: name.into(),
            title: None,
            canvas: Canvas::new(1920.0, 1080.0, 30.0),
            matches_first_clip: false,
        }
    }
}

/// `project.json` as it was read, and what it says.
#[derive(Debug)]
pub(crate) struct ProjectFile {
    pub text: String,
    pub value: Arc<Value>,
    pub project: Arc<Project>,
}

impl Projects {
    pub fn modules(&self) -> &Arc<Modules> {
        &self.modules
    }

    pub fn new(modules: Arc<Modules>, recents: Recents) -> Self {
        Self {
            modules,
            recents,
            newest_shown: Arc::default(),
            gives_way: false,
        }
    }

    /// Those that this program opens for an agent alone. It looks at `is_wanted` and lets go of one
    /// when another program waits for it.
    pub fn giving_way(self) -> Self {
        Self {
            gives_way: true,
            ..self
        }
    }

    pub fn gives_way(&self) -> bool {
        self.gives_way
    }

    pub fn recents(&self) -> &Recents {
        &self.recents
    }

    /// Makes `<name>.uncut` in the parent folder and opens it.
    pub fn create(&self, new: &NewProject) -> Result<OpenProject, ProjectError> {
        if !is_folder_name(&new.name) {
            let message = format!("\"{}\" can't be used as a folder name", new.name);
            return Err(ProjectError::new(Reason::InvalidName, message));
        }
        let parent = real_folder(&new.parent, "The parent folder")?;
        let folder = parent.join(format!("{}.uncut", new.name));
        let title = new.title.as_ref().unwrap_or(&new.name);
        if !is_title(title) {
            let message = format!("\"{title}\" can't be used as the name of a project");
            return Err(ProjectError::new(Reason::InvalidName, message));
        }
        let project = empty_project(title, &new.canvas);
        let problems = validate_project(&project, &self.modules);
        if !problems.is_empty() {
            let error = ProjectError::new(Reason::Invalid, "The new project would be invalid");
            return Err(error.at(&folder).with(problems));
        }
        let file = ProjectFile::from_value(&folder, file_text(&project), project)?;
        fs::create_dir(&folder).map_err(|error| match error.kind() {
            ErrorKind::AlreadyExists => {
                let message = format!("{} already exists", folder.display());
                ProjectError::new(Reason::Exists, message).at(&folder)
            }
            _ => ProjectError::io(&folder, error),
        })?;
        if let Err(error) = fill(&folder, &file.text, new) {
            let _ = fs::remove_dir_all(&folder);
            return Err(ProjectError::io(&folder, error));
        }
        let lock = take_lock(&folder, self.gives_way)?;
        Ok(OpenProject::begin(self.clone(), folder, file, lock, true))
    }

    /// Opens a project folder. Refused at once while another process has it open, and after a while
    /// when that one works for an agent and doesn't let go.
    pub fn open(&self, folder: &Path) -> Result<OpenProject, ProjectError> {
        let folder = real_folder(folder, "The project folder")?;
        let before = self.read(&folder)?;
        let lock = take_lock(&folder, self.gives_way)?;
        let file = match read_text(&folder)? == before.text {
            true => before,
            false => self.read(&folder)?,
        };
        Ok(OpenProject::begin(self.clone(), folder, file, lock, false))
    }

    /// Refused as a whole when a file that Uncut writes would lead out of the project.
    pub(crate) fn read(&self, folder: &Path) -> Result<ProjectFile, ProjectError> {
        check_own_files(folder).map_err(|error| cant_open(folder, &error))?;
        let text = read_text(folder)?;
        let value = json::parse(&text).map_err(|error| {
            let problem = Problem::new("json", "/", error.to_string());
            ProjectError::new(Reason::Invalid, "project.json is not valid JSON")
                .at(folder)
                .with(vec![problem])
        })?;
        let problems = validate_project(&value, &self.modules);
        if !problems.is_empty() {
            return Err(invalid(folder, problems));
        }
        ProjectFile::from_value(folder, text, value)
    }

    /// The highest revision shown for a folder while the app runs. A history that starts over goes
    /// on after it, so that a late answer never looks like news.
    pub(crate) fn newest_shown(&self, folder: &Path) -> i64 {
        let shown = self
            .newest_shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        shown.get(folder).copied().unwrap_or(-1)
    }

    pub(crate) fn note_shown(&self, folder: &Path, revision: i64) {
        let mut shown = self
            .newest_shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let newest = shown.entry(folder.to_path_buf()).or_insert(revision);
        *newest = revision.max(*newest);
    }
}

impl ProjectFile {
    fn from_value(folder: &Path, text: String, value: Value) -> Result<Self, ProjectError> {
        let project = Project::from_value(value.clone()).map_err(|error| {
            let expected = format!("expected {}", error.expected);
            invalid(folder, vec![Problem::new("schema", error.path, expected)])
        })?;
        Ok(Self {
            text,
            value: Arc::new(value),
            project: Arc::new(project),
        })
    }
}

fn cant_open(folder: &Path, error: &io::Error) -> ProjectError {
    let reason = match LeadsOut::is_why(error) {
        true => Reason::InvalidPath,
        false => Reason::Io,
    };
    ProjectError::new(
        reason,
        format!("This project can't be opened. {}", trouble::sentence(error)),
    )
    .at(folder)
}

fn invalid(folder: &Path, problems: Vec<Problem>) -> ProjectError {
    let count = problems.len();
    let plural = if count == 1 { "" } else { "s" };
    ProjectError::new(
        Reason::Invalid,
        format!("project.json has {count} problem{plural}"),
    )
    .at(folder)
    .with(problems)
}

/// The text of `project.json`, decoded as the TypeScript app does: without a byte order mark, and
/// with a replacement character for bytes that aren't UTF-8.
pub(crate) fn read_text(folder: &Path) -> Result<String, ProjectError> {
    let bytes = fs::read(folder.join(PROJECT_FILE)).map_err(|error| {
        let missing = format!("No project.json in {}", folder.display());
        ProjectError::reading(folder, &error, missing)
    })?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

pub(crate) fn real_folder(folder: &Path, label: &str) -> Result<PathBuf, ProjectError> {
    if !folder.is_absolute() {
        let message = format!(
            "{label} must be an absolute path, got \"{}\"",
            folder.display()
        );
        return Err(ProjectError::new(Reason::InvalidPath, message));
    }
    fs::canonicalize(folder).map_err(|error| {
        let missing = format!("{} does not exist", folder.display());
        ProjectError::reading(folder, &error, missing)
    })
}

/// What the note of a project that waits for its first clip says: the format it was made with.
/// Another one was chosen since.
pub fn format_note(canvas: &Canvas) -> String {
    format!("{} {} {}", canvas.width, canvas.height, canvas.fps)
}

fn fill(folder: &Path, project: &str, new: &NewProject) -> std::io::Result<()> {
    for name in ["graphics", "media", CACHE] {
        fs::create_dir(folder.join(name))?;
    }
    if new.matches_first_clip {
        let note = folder.join(CACHE).join(MATCH_FIRST_CLIP);
        fs::write(note, format_note(&new.canvas))?;
    }
    fs::write(folder.join(".gitignore"), GITIGNORE)?;
    write_in_project(folder, PROJECT_FILE, project)
}

fn is_title(title: &str) -> bool {
    !text::trim(title).is_empty() && text::utf16_len(title) <= MAX_NAME_LENGTH
}

fn is_folder_name(name: &str) -> bool {
    let is_refused =
        |character: char| character <= '\u{1f}' || matches!(character, '\u{7f}' | '/' | '\\' | ':');
    !name.is_empty()
        && text::utf16_len(name) <= MAX_NAME_LENGTH
        && text::trim(name) == name
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains(is_refused)
}

fn empty_project(name: &str, canvas: &Canvas) -> Value {
    json!({
        "format": "uncut/0",
        "name": name,
        "canvas": canvas.to_value(),
        "textLooks": TEXT_LOOKS,
        "media": [],
        "tracks": [
            {"id": "text", "kind": "text", "name": "Text", "items": []},
            {"id": "main", "kind": "video", "role": "main", "name": "Main", "items": []},
            {"id": "audio", "kind": "audio", "name": "Audio", "items": []},
        ],
    })
}

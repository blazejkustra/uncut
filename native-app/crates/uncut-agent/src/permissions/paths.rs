//! Where a path leads: written out, with links followed, and which of Uncut's own files it is.

use std::fs;
use std::path::Path;

use uncut_compat::text::trim;

use crate::js::{patterns, patterns_in_any_case};
use crate::posix;

patterns! {
    PATH_IN_TEXT = r#"(?:^|[\s"'`(<\[])((?:~|\$HOME|\$\{HOME\}|\/)(?:\\ |[^\s"'`)<>\]])*)"#;
    WHOLE_PATH = r"^(?:\/|~\/|\$HOME\/|\$\{HOME\}\/)[^\n]";
}
patterns_in_any_case! {
    PROJECT_FOLDER = r"\.uncut$";
    REFERENCE_READ = r"^(?:project\.json$|brief\.json$|storyboard\.json$|(?:graphics|brand|reviews)(?:\/|$))";
    REFERENCE_LIST = r"^(?:$|media(?:\/|$))";
}

const USABLE_FOLDERS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    File,
    Folder,
}

/// The disk as the rules see it.
pub trait Disk {
    /// The path without links, if there is something at it.
    fn real(&self, path: &str) -> Option<String>;
    /// The names in a folder.
    fn names(&self, folder: &str) -> Option<Vec<String>>;
    fn kind(&self, path: &str) -> Option<FileKind>;
}

pub struct RealDisk;

impl Disk for RealDisk {
    fn real(&self, path: &str) -> Option<String> {
        let real = fs::canonicalize(path).ok()?;
        real.into_os_string().into_string().ok()
    }

    fn names(&self, folder: &str) -> Option<Vec<String>> {
        let entries = fs::read_dir(folder).ok()?;
        let name = |entry: std::io::Result<fs::DirEntry>| {
            entry
                .ok()
                .map(|it| it.file_name().to_string_lossy().into_owned())
        };
        entries.map(name).collect()
    }

    fn kind(&self, path: &str) -> Option<FileKind> {
        let found = fs::metadata(Path::new(path)).ok()?;
        match found.is_dir() {
            true => Some(FileKind::Folder),
            false => Some(FileKind::File),
        }
    }
}

/// `~`, `$HOME` and `${HOME}` at the start written out. Anything else only loses white space.
pub fn expand_home(path: &str, home: &str) -> String {
    let path = trim(path);
    let rest = ["~", "$HOME", "${HOME}"]
        .iter()
        .find_map(|mark| path.strip_prefix(mark))
        .filter(|rest| rest.is_empty() || rest.starts_with('/'));
    match rest.map(|rest| rest.trim_start_matches('/')) {
        None => path.to_string(),
        Some("") => home.to_string(),
        Some(rest) => posix::join(home, rest),
    }
}

pub fn absolute(path: &str, base: &str, home: &str) -> String {
    posix::resolve(base, &expand_home(path, home))
}

/// Whether the path is the folder or in it. A name that starts with two dots counts as outside.
pub fn inside(path: &str, folder: &str) -> bool {
    posix::below(path, folder).is_some_and(|rest| !rest.starts_with(".."))
}

/// A path for people: from the project if it is in it, else from the home folder.
pub fn shown(path: &str, project: &str, home: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let path = absolute(path, project, home);
    if inside(&path, project) && path != project {
        return posix::below(&path, project).unwrap_or_default().to_string();
    }
    if inside(&path, home) && path != home {
        return format!("~/{}", posix::below(&path, home).unwrap_or_default());
    }
    path
}

/// The path with links followed as far as it exists. The rest of it is kept as it is.
pub fn real(path: &str, base: &str, home: &str, disk: &dyn Disk) -> String {
    let path = absolute(path, base, home);
    let mut existing = path.as_str();
    loop {
        let rest = posix::below(&path, existing).unwrap_or_default();
        if let Some(found) = disk.real(existing) {
            return posix::join(&found, rest);
        }
        let parent = posix::dirname(existing);
        if parent == existing {
            return path.clone();
        }
        existing = parent;
    }
}

/// Claude Code's folder when CLAUDE_CONFIG_DIR moved it: as set, and without links.
pub fn claude_folders(set: Option<&str>, home: &str, disk: &dyn Disk) -> Vec<String> {
    let set = trim(set.unwrap_or_default());
    if set.is_empty() {
        return Vec::new();
    }
    let folder = absolute(set, home, home);
    let real = real(&folder, home, home, disk);
    match real == folder {
        true => vec![folder],
        false => vec![folder, real],
    }
}

/// Files that only Uncut writes. The disk may not tell upper from lower case, so neither does this.
pub fn is_owned(path: &str, project: &str) -> bool {
    let (path, project) = (path.to_lowercase(), project.to_lowercase());
    if !inside(&path, &project) {
        return false;
    }
    let rest = posix::below(&path, &project).unwrap_or_default();
    rest == "project.json"
        || rest == "brand/active.json"
        || rest == "agent"
        || rest.starts_with("agent/")
        || rest.starts_with("history.db")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reference {
    Read,
    /// The folder and its media are only listed.
    List,
}

/// What of another project may be looked at as an example: never its history, chats or hidden files.
pub fn reference(
    path: &str,
    project: &str,
    home: &str,
    data_folder: Option<&str>,
) -> Option<Reference> {
    let parts: Vec<&str> = path.split('/').collect();
    let at = parts
        .iter()
        .position(|part| PROJECT_FOLDER.is_match(part))?;
    let folder = parts[..=at].join("/");
    let (low_folder, low_project) = (folder.to_lowercase(), project.to_lowercase());
    if inside(&low_folder, &low_project) || inside(&low_project, &low_folder) {
        return None;
    }
    let is_app_data = inside(&folder, &posix::join(home, "Library"))
        || data_folder.is_some_and(|data| inside(&folder, data));
    if is_app_data || parts.iter().any(|part| part.starts_with('.')) {
        return None;
    }
    let rest = parts[at + 1..].join("/");
    if REFERENCE_READ.is_match(&rest) {
        return Some(Reference::Read);
    }
    REFERENCE_LIST.is_match(&rest).then_some(Reference::List)
}

/// Why a folder can't be given to the agent.
pub fn root_problem(folder: &str, home: &str) -> Option<String> {
    if !inside(folder, home) || folder == home {
        return Some("it isn't inside your home folder".to_string());
    }
    let rest = posix::below(folder, home).unwrap_or_default();
    let parts: Vec<&str> = rest.split('/').collect();
    let first = parts[0];
    if first == "Library" {
        return Some("it's in ~/Library".to_string());
    }
    if parts.len() == 1 && ["Documents", "Desktop", "Downloads"].contains(&first) {
        return Some(format!("it's all of ~/{first}; paste a folder inside it"));
    }
    let is_hidden = parts.iter().any(|part| part.starts_with('.'));
    is_hidden.then(|| "it's a hidden folder".to_string())
}

/// A folder that a message names, itself or by a file in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedFolder {
    pub folder: String,
    pub is_by_file: bool,
    /// Why it can't be given to the agent.
    pub problem: Option<String>,
}

/// The folders outside the project that a message names and that exist, at most eight good ones.
pub fn named_folders(text: &str, project: &str, home: &str, disk: &dyn Disk) -> Vec<NamedFolder> {
    let mut found: Vec<NamedFolder> = Vec::new();

    let mut usable = 0;
    for mention in PATH_IN_TEXT.captures_iter(text) {
        let Some(named) = named_folder(&mention[1], project, home, disk) else {
            continue;
        };
        if inside(&named.folder, project) || found.iter().any(|it| it.folder == named.folder) {
            continue;
        }
        if named.problem.is_some() && named.is_by_file {
            continue;
        }
        usable += usize::from(named.problem.is_none());
        found.push(named);
        if usable >= USABLE_FOLDERS {
            break;
        }
    }
    found
}

fn named_folder(mention: &str, project: &str, home: &str, disk: &dyn Disk) -> Option<NamedFolder> {
    let path = mention.replace("\\ ", " ");
    let path = path.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    if !WHOLE_PATH.is_match(path) {
        return None;
    }
    let path = absolute(path, project, home);
    let kind = disk.kind(&path)?;
    let folder = match kind {
        FileKind::Folder => path.as_str(),
        FileKind::File => posix::dirname(&path),
    };
    let folder = real(folder, project, home, disk);
    Some(NamedFolder {
        problem: root_problem(&folder, home),
        folder,
        is_by_file: kind == FileKind::File,
    })
}

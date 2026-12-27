//! What lies in a folder of copies: finished ones, and what a run that never ended left behind.

use std::path::{Path, PathBuf};
use std::{fs, io};

use rustix::process::{Pid, test_kill_process};
use uncut_store::place_in_project;

/// How the TypeScript app names a copy that isn't finished, and the folder of its pieces.
const UNFINISHED: [&str; 2] = [".part", ".chunks-"];
pub(super) const TEMPORARY: &str = ".tmp-";

/// A file or a folder among the copies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyFile {
    /// The name of the finished copy it is, or was to become.
    pub name: String,
    pub state: CopyFileState,
    path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyFileState {
    Finished,
    BeingMade,
    /// Whoever was making it is gone.
    Abandoned,
}

impl CopyFile {
    fn at(path: PathBuf) -> Option<Self> {
        let file_name = path.file_name()?.to_str()?;
        let (name, state) = read_name(file_name);
        Some(Self {
            name: name.to_owned(),
            state,
            path,
        })
    }

    pub fn remove(&self) -> io::Result<()> {
        let is_folder = fs::symlink_metadata(&self.path)?.is_dir();
        if is_folder {
            fs::remove_dir_all(&self.path)
        } else {
            fs::remove_file(&self.path)
        }
    }
}

/// Removes an unfinished file, with the hidden one that the video writer of macOS has beside it and
/// that stays when its process is killed.
pub(super) fn remove_unfinished(file: &Path) {
    let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else {
        return;
    };
    let name = name.as_encoded_bytes();
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    for entry in entries.filter(|it| it.file_name().as_encoded_bytes().starts_with(name)) {
        let _ = fs::remove_file(entry.path());
    }
}

/// Everything in a folder of copies. Empty when the project has no such folder, or one that a link
/// leads out of it.
pub fn copies_in(project: &Path, folder: &Path) -> Vec<CopyFile> {
    let folder = place_in_project(project, folder);
    let entries = folder.and_then(fs::read_dir).into_iter().flatten();
    let entries = entries.flatten();
    entries
        .filter_map(|entry| CopyFile::at(entry.path()))
        .collect()
}

fn read_name(file_name: &str) -> (&str, CopyFileState) {
    let hidden = file_name.strip_prefix('.');
    if let Some((name, maker)) = hidden.and_then(|name| name.split_once(TEMPORARY)) {
        let state = if is_running(maker) {
            CopyFileState::BeingMade
        } else {
            CopyFileState::Abandoned
        };
        return (name, state);
    }
    let unfinished = UNFINISHED
        .iter()
        .find_map(|mark| file_name.split_once(mark));
    match unfinished {
        Some((name, _)) => (name, CopyFileState::Abandoned),
        None => (file_name, CopyFileState::Finished),
    }
}

/// `maker` begins with the number of a process.
fn is_running(maker: &str) -> bool {
    let number = maker
        .split('-')
        .next()
        .and_then(|number| number.parse().ok());
    let process = number.and_then(Pid::from_raw);
    process.is_some_and(|process| test_kill_process(process).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No process has a number this high.
    const NOBODY: i32 = 99_999_999;

    #[test]
    fn an_unfinished_file_goes_with_the_one_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let unfinished = folder.path().join(".a.mp4.tmp-1-1.mp4");
        for name in [
            ".a.mp4.tmp-1-1.mp4",
            ".a.mp4.tmp-1-1.mp4.sb-62f6a522-sMJbtg",
            "a.mp4",
        ] {
            fs::write(folder.path().join(name), "").unwrap();
        }
        remove_unfinished(&unfinished);
        let left = fs::read_dir(folder.path()).unwrap().flatten();
        let left: Vec<_> = left.map(|entry| entry.file_name()).collect();
        assert_eq!(left, ["a.mp4"]);
    }

    #[test]
    fn a_folder_tells_finished_copies_from_others() {
        let project = tempfile::tempdir().unwrap();
        let folder = project.path().join("copies");
        fs::create_dir(&folder).unwrap();
        let own = std::process::id();
        let files = [
            ("m--0123456789ab.mp4".to_owned(), CopyFileState::Finished),
            (format!(".a.mp4.tmp-{own}-0.mp4"), CopyFileState::BeingMade),
            (
                format!(".b.mp4.tmp-{NOBODY}-3.mp4"),
                CopyFileState::Abandoned,
            ),
            (".c.mp4.tmp-x".to_owned(), CopyFileState::Abandoned),
            ("d.mp4.part".to_owned(), CopyFileState::Abandoned),
        ];
        for (name, _) in &files {
            fs::write(folder.join(name), "").unwrap();
        }
        fs::create_dir(folder.join("e.mp4.chunks-abc")).unwrap();
        let mut found = copies_in(project.path(), &folder);
        found.sort_by(|a, b| a.name.cmp(&b.name));
        let states: Vec<_> = found.iter().map(|file| (&*file.name, file.state)).collect();
        assert_eq!(
            states,
            [
                ("a.mp4", CopyFileState::BeingMade),
                ("b.mp4", CopyFileState::Abandoned),
                ("c.mp4", CopyFileState::Abandoned),
                ("d.mp4", CopyFileState::Abandoned),
                ("e.mp4", CopyFileState::Abandoned),
                ("m--0123456789ab.mp4", CopyFileState::Finished),
            ]
        );
        for file in found {
            file.remove().unwrap();
        }
        assert_eq!(copies_in(project.path(), &folder), []);
        assert_eq!(
            copies_in(project.path(), &project.path().join("missing")),
            []
        );
    }

    #[test]
    fn files_behind_a_link_out_of_the_project_are_no_copies() {
        let [project, elsewhere] = [(), ()].map(|()| tempfile::tempdir().unwrap());
        fs::write(elsewhere.path().join("holiday.mp4"), "").unwrap();
        let folder = project.path().join("copies");
        std::os::unix::fs::symlink(elsewhere.path(), &folder).unwrap();
        assert_eq!(copies_in(project.path(), &folder), []);
    }
}

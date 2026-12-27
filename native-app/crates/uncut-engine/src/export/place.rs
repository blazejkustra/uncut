//! Where an unfinished video lies, and how the finished one gets its name.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rustix::fs::{CWD, RenameFlags, renameat_with};
use rustix::io::Errno;
use rustix::process::{Pid, test_kill_process};

use crate::{EngineError, MediaLibrary};
use uncut_media::trouble;

const PREFIX: &str = ".uncut-export-";
/// A folder of a computer we can't ask is taken for left behind after this long.
const LEFT_BEHIND: Duration = Duration::from_secs(2 * 24 * 60 * 60);
const MOST_NAMES: u32 = 1000;

/// A hidden folder beside the video to come, on the same disk. Whatever is in it goes with it, also
/// what an encoder writes late.
pub(super) struct WorkFolder(PathBuf);

impl WorkFolder {
    pub fn beside(output: &Path) -> Result<Self, EngineError> {
        let parent = parent_of(output);
        sweep(parent);
        let start = format!("{PREFIX}{}-{}", computer(), std::process::id());
        for number in 0..MOST_NAMES {
            let folder = parent.join(format!("{start}-{number}"));
            match fs::create_dir(&folder) {
                Ok(()) => return Ok(Self(folder)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(refused(&error, parent)),
            }
        }
        Err(refused(&io::ErrorKind::AlreadyExists.into(), parent))
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for WorkFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Gives a finished file its name. Without `overwrite` nothing that has the name is replaced, also
/// when it came a moment ago.
pub(super) fn put_in_place(file: &Path, output: &Path, overwrite: bool) -> Result<(), EngineError> {
    let parent = parent_of(output);
    File::open(file)
        .and_then(|file| file.sync_all())
        .map_err(|error| refused(&error, parent))?;
    let moved = if overwrite {
        fs::rename(file, output)
    } else {
        rename_to_new(file, output)
    };
    match moved {
        Ok(()) => {
            // The name itself. Not every file system can do it, and the video is there anyway.
            let _ = File::open(parent).and_then(|parent| parent.sync_all());
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            Err(EngineError::Exists(output.to_path_buf()))
        }
        Err(error) => Err(refused(&error, parent)),
    }
}

fn rename_to_new(file: &Path, output: &Path) -> io::Result<()> {
    match renameat_with(CWD, file, CWD, output, RenameFlags::NOREPLACE) {
        Err(Errno::NOTSUP | Errno::INVAL | Errno::NOSYS) => {
            if output.symlink_metadata().is_ok() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::rename(file, output)
        }
        renamed => Ok(renamed?),
    }
}

/// Whether the video would take the place of a file the edit uses.
pub(super) fn replaces_media<'a>(
    output: &Path,
    media: impl Iterator<Item = &'a uncut_model::Id>,
    library: &dyn MediaLibrary,
) -> bool {
    let output = real(output);
    let mut originals = media.filter_map(|media| library.original(media));
    originals.any(|address| match address {
        uncut_media::MediaAddress::File(path) => real(&path) == output,
        uncut_media::MediaAddress::Url { .. } => false,
    })
}

/// The path without links, also of a file that isn't there yet.
fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| {
        let parent = parent_of(path);
        let parent = parent.canonicalize().unwrap_or_else(|_| parent.into());
        parent.join(path.file_name().unwrap_or_default())
    })
}

fn parent_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

/// Removes what an export to `output` that was killed has left behind.
pub fn clean_up_after(output: &Path) {
    sweep(parent_of(output));
}

fn sweep(parent: &Path) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let maker = name.to_str().and_then(|name| name.strip_prefix(PREFIX));
        if maker.is_some_and(|maker| is_left_behind(maker, &entry)) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn is_left_behind(maker: &str, folder: &fs::DirEntry) -> bool {
    let mut parts = maker.split('-');
    let (computer_name, process) = (parts.next(), parts.next());
    let process = process.and_then(|process| process.parse().ok());
    if let Some(process) = process.and_then(Pid::from_raw)
        && computer_name == Some(&computer())
    {
        return test_kill_process(process) == Err(Errno::SRCH);
    }
    let changed = folder.metadata().and_then(|metadata| metadata.modified());
    let age = changed.map(|changed| SystemTime::now().duration_since(changed));
    age.is_ok_and(|age| age.is_ok_and(|age| age > LEFT_BEHIND))
}

/// A folder on the network may be written to from several computers.
fn computer() -> String {
    let system = rustix::system::uname();
    let name = system.nodename().to_string_lossy().into_owned();
    let letters = name.chars().filter(char::is_ascii_alphanumeric);
    letters.take(24).collect()
}

fn refused(error: &io::Error, folder: &Path) -> EngineError {
    EngineError::Refused(why_not_writable(error, folder))
}

/// Why nothing could be written to a folder, as a sentence.
pub fn why_not_writable(error: &io::Error, folder: &Path) -> String {
    let folder = folder.display();
    match error.kind() {
        io::ErrorKind::PermissionDenied => {
            format!("Uncut isn't allowed to write in {folder}. Choose another folder.")
        }
        io::ErrorKind::ReadOnlyFilesystem => {
            format!("{folder} is read-only. Choose another folder.")
        }
        io::ErrorKind::StorageFull => DISK_FULL.into(),
        io::ErrorKind::QuotaExceeded => {
            "You're over your disk quota. Free some space, then export again.".into()
        }
        io::ErrorKind::NotFound => {
            format!("{folder} isn't there any more. Choose another folder.")
        }
        _ => format!(
            "The video can't be written to {folder}: {}.",
            trouble::reason(error)
        ),
    }
}

pub(super) const DISK_FULL: &str =
    "The disk is full. Free some space or choose another disk, then export again.";

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        fs::write(path, text).unwrap();
    }

    #[test]
    fn a_finished_file_replaces_nothing_unless_it_may() {
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("a.mp4");
        let work = WorkFolder::beside(&output).unwrap();
        let file = work.file("video");
        write(&file, "one");
        put_in_place(&file, &output, false).unwrap();
        write(&file, "two");
        let refused = put_in_place(&file, &output, false);
        assert!(matches!(refused, Err(EngineError::Exists(path)) if path == output));
        assert_eq!(fs::read_to_string(&output).unwrap(), "one");
        put_in_place(&file, &output, true).unwrap();
        assert_eq!(fs::read_to_string(&output).unwrap(), "two");
        drop(work);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn only_folders_of_dead_exports_are_swept() {
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("a.mp4");
        let mut dead = std::process::Command::new("true").spawn().unwrap();
        dead.wait().unwrap();
        let make = |maker: String| {
            let made = folder.path().join(format!("{PREFIX}{maker}"));
            fs::create_dir(&made).unwrap();
            write(&made.join("video.mp4"), "half");
            made
        };
        let left = make(format!("{}-{}-0", computer(), dead.id()));
        let elsewhere = make(format!("other-{}-0", dead.id()));
        let running = WorkFolder::beside(&output).unwrap();
        let second = WorkFolder::beside(&output).unwrap();
        assert!(!left.exists() && elsewhere.exists());
        assert!(running.0.exists() && running.0 != second.0);
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_named() {
        let refused = WorkFolder::beside(Path::new("/nowhere/at/all/a.mp4")).err();
        let refused = refused.map(|error| error.to_string());
        let expected = "/nowhere/at/all isn't there any more. Choose another folder.";
        assert_eq!(refused.as_deref(), Some(expected));
    }
}

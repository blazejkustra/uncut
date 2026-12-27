//! A digest of a skill's folder, so that no file in it changes unseen.

use std::collections::HashSet;
use std::fs::{self, File, Metadata};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Of a longer file only its size and times count. No program can set the last one.
const LONGEST_READ: u64 = 1024 * 1024;

pub fn digest(folder: &Path) -> String {
    let mut walk = Walk::default();
    if let Err(error) = walk.add_folder(folder) {
        walk.say(error.kind().to_string().as_bytes());
    }
    let digest = walk.digest.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Default)]
struct Walk {
    digest: Sha256,
    /// Without links, which may lead in a circle.
    entered: HashSet<PathBuf>,
}

impl Walk {
    fn add(&mut self, path: &Path) {
        self.say(path.file_name().unwrap_or_default().as_bytes());
        if let Ok(to) = fs::read_link(path) {
            self.say(to.as_os_str().as_bytes());
        }
        let added = match fs::metadata(path) {
            Ok(about) if about.is_dir() => self.add_folder(path),
            Ok(about) => self.add_file(path, &about),
            Err(error) => Err(error),
        };
        if let Err(error) = added {
            self.say(error.kind().to_string().as_bytes());
        }
    }

    fn add_folder(&mut self, folder: &Path) -> io::Result<()> {
        if !self.entered.insert(folder.canonicalize()?) {
            return Ok(());
        }
        let entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
        let mut paths: Vec<_> = entries.iter().map(|entry| entry.path()).collect();
        paths.sort();
        self.say(&paths.len().to_le_bytes());
        paths.iter().for_each(|path| self.add(path));
        Ok(())
    }

    fn add_file(&mut self, file: &Path, about: &Metadata) -> io::Result<()> {
        let is_read = about.is_file() && about.len() <= LONGEST_READ;
        let mut text = Vec::new();
        if is_read {
            io::copy(&mut File::open(file)?, &mut text)?;
        } else {
            let times = [
                about.mtime(),
                about.mtime_nsec(),
                about.ctime(),
                about.ctime_nsec(),
            ];
            text.extend(about.len().to_le_bytes());
            text.extend(times.iter().flat_map(|time| time.to_le_bytes()));
        }
        self.say(&text);
        Ok(())
    }

    /// With its length, so that two texts never look like one other.
    fn say(&mut self, text: &[u8]) {
        self.digest.update((text.len() as u64).to_le_bytes());
        self.digest.update(text);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn every_change_in_the_folder_changes_the_digest() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("skill");
        let outside = root.path().join("outside.sh");
        fs::create_dir_all(folder.join("scripts")).unwrap();
        fs::write(&outside, "a").unwrap();
        symlink(&outside, folder.join("link.sh")).unwrap();
        symlink(&folder, folder.join("circle")).unwrap();
        fs::write(folder.join("long"), vec![1; 2 * 1024 * 1024]).unwrap();
        let mut seen = HashSet::from([digest(&folder)]);
        assert!(!seen.insert(digest(&folder)));
        let changes: [&dyn Fn() -> io::Result<()>; 6] = [
            &|| fs::write(folder.join("scripts/a.sh"), "a"),
            &|| fs::write(folder.join("scripts/a.sh"), "b"),
            &|| fs::rename(folder.join("scripts/a.sh"), folder.join("b.sh")),
            &|| fs::write(&outside, "b"),
            &|| fs::write(folder.join("long"), vec![2; 2 * 1024 * 1024]),
            &|| fs::remove_file(folder.join("link.sh")),
        ];
        for (number, change) in changes.iter().enumerate() {
            change().unwrap();
            assert!(seen.insert(digest(&folder)), "change {number}");
        }
    }
}

//! The files of a skill's folder, read so that none changes unseen. A folder can come from someone
//! else, so what is read has an end, and links in it are left out.

use std::fs::{self, File, Metadata};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Of a longer file only its size and times count. No program can set the last one.
const LONGEST_READ: u64 = 1024 * 1024;
const MOST_FILES: usize = 200;
const MOST_BYTES: u64 = 20 * 1024 * 1024;
const DEEPEST: usize = 6;

/// Relative to the skill's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillFile {
    pub path: PathBuf,
    pub bytes: u64,
}

pub struct SkillFiles {
    pub files: Vec<SkillFile>,
    pub links: Vec<PathBuf>,
    pub digest: String,
    /// Why the folder wasn't read to its end. Such a skill doesn't load.
    pub problem: Option<String>,
}

pub fn read(folder: &Path) -> SkillFiles {
    let mut walk = Walk {
        root: folder,
        digest: Sha256::new(),
        files: Vec::new(),
        links: Vec::new(),
        bytes: 0,
    };
    let problem = walk.add_folder(folder, 0).err();
    walk.say(problem.as_deref().unwrap_or_default().as_bytes());
    let digest = walk.digest.finalize();
    SkillFiles {
        files: walk.files,
        links: walk.links,
        digest: digest.iter().map(|byte| format!("{byte:02x}")).collect(),
        problem,
    }
}

struct Walk<'a> {
    root: &'a Path,
    digest: Sha256,
    files: Vec<SkillFile>,
    links: Vec<PathBuf>,
    bytes: u64,
}

fn unreadable(error: &io::Error) -> String {
    format!("Its folder can't be read: {error}")
}

impl Walk<'_> {
    fn add_folder(&mut self, folder: &Path, depth: usize) -> Result<(), String> {
        if depth > DEEPEST {
            return Err(format!("Its folders are more than {DEEPEST} deep."));
        }
        let mut paths = Vec::new();
        for entry in fs::read_dir(folder).map_err(|error| unreadable(&error))? {
            paths.push(entry.map_err(|error| unreadable(&error))?.path());
            if paths.len() + self.files.len() + self.links.len() > MOST_FILES {
                return Err(format!("It has more than {MOST_FILES} files."));
            }
        }
        paths.sort();
        self.say(&paths.len().to_le_bytes());
        paths.iter().try_for_each(|path| self.add(path, depth))
    }

    fn add(&mut self, path: &Path, depth: usize) -> Result<(), String> {
        self.say(path.file_name().unwrap_or_default().as_bytes());
        let about = path
            .symlink_metadata()
            .map_err(|error| unreadable(&error))?;
        let name = path.strip_prefix(self.root).unwrap_or(path).to_path_buf();
        if about.is_dir() {
            return self.add_folder(path, depth + 1);
        }
        if !about.is_file() {
            let to = fs::read_link(path).unwrap_or_default();
            self.say(to.as_os_str().as_bytes());
            self.links.push(name);
            return Ok(());
        }
        self.bytes += about.len();
        if self.bytes > MOST_BYTES {
            let most = MOST_BYTES / 1024 / 1024;
            return Err(format!("Its files are over {most} MB."));
        }
        self.files.push(SkillFile {
            path: name,
            bytes: about.len(),
        });
        self.add_file(path, &about)
            .map_err(|error| unreadable(&error))
    }

    fn add_file(&mut self, file: &Path, about: &Metadata) -> io::Result<()> {
        if about.len() <= LONGEST_READ {
            self.say(&fs::read(file)?);
            return Ok(());
        }
        let times = [
            about.mtime(),
            about.mtime_nsec(),
            about.ctime(),
            about.ctime_nsec(),
        ];
        self.say(&about.len().to_le_bytes());
        times
            .iter()
            .for_each(|time| self.digest.update(time.to_le_bytes()));
        Ok(())
    }

    /// With its length, so that two texts never look like one other.
    fn say(&mut self, text: &[u8]) {
        self.digest.update((text.len() as u64).to_le_bytes());
        self.digest.update(text);
    }
}

/// Copies what `read` found. A file that became a link since isn't followed.
pub fn copy(skill: &SkillFiles, from: &Path, to: &Path) -> io::Result<()> {
    for file in &skill.files {
        let is_text = file.path.to_string_lossy().eq_ignore_ascii_case("skill.md");
        if is_text {
            continue;
        }
        let place = to.join(&file.path);
        if let Some(folder) = place.parent() {
            fs::create_dir_all(folder)?;
        }
        let source = from.join(&file.path);
        if !source.symlink_metadata()?.is_file() {
            continue;
        }
        let source = File::open(source)?;
        let mode = source.metadata()?.permissions();
        let mut copy = File::create_new(&place)?;
        io::copy(&mut io::Read::take(source, MOST_BYTES), &mut copy)?;
        copy.set_permissions(mode)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn every_change_in_the_folder_changes_the_digest() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("skill");
        fs::create_dir_all(folder.join("scripts")).unwrap();
        symlink("/etc/hosts", folder.join("link")).unwrap();
        fs::write(folder.join("long"), vec![1; 2 * 1024 * 1024]).unwrap();
        let digest = || read(&folder).digest;
        let mut seen = HashSet::from([digest()]);
        assert!(!seen.insert(digest()));
        let changes: [&dyn Fn() -> io::Result<()>; 5] = [
            &|| fs::write(folder.join("scripts/a.sh"), "a"),
            &|| fs::write(folder.join("scripts/a.sh"), "b"),
            &|| fs::rename(folder.join("scripts/a.sh"), folder.join("b.sh")),
            &|| fs::write(folder.join("long"), vec![2; 2 * 1024 * 1024]),
            &|| fs::remove_file(folder.join("link")),
        ];
        for (number, change) in changes.iter().enumerate() {
            change().unwrap();
            assert!(seen.insert(digest()), "change {number}");
        }
    }

    #[test]
    fn links_are_left_out_and_a_folder_without_end_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let (folder, copied) = (root.path().join("skill"), root.path().join("copy"));
        fs::create_dir_all(folder.join("notes")).unwrap();
        fs::write(root.path().join("secret"), "s").unwrap();
        fs::write(folder.join("notes/a.txt"), "a").unwrap();
        symlink(root.path().join("secret"), folder.join("secret")).unwrap();
        symlink("/", folder.join("disk")).unwrap();
        let found = read(&folder);
        assert_eq!(found.problem, None);
        assert_eq!(found.links.len(), 2);
        copy(&found, &folder, &copied).unwrap();
        assert_eq!(fs::read_to_string(copied.join("notes/a.txt")).unwrap(), "a");
        assert!(!copied.join("secret").exists() && !copied.join("disk").exists());
        for number in 0..=MOST_FILES {
            fs::write(folder.join(format!("{number}")), "").unwrap();
        }
        let problem = read(&folder).problem.unwrap();
        assert_eq!(problem, "It has more than 200 files.");
    }
}

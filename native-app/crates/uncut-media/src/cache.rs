//! Files made from media, kept in the project under a name that changes with the media's file.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha1::{Digest, Sha1};
use uncut_compat::number;
use uncut_store::folder_in_project;

const KEY_LENGTH: usize = 12;

static WRITES: AtomicU64 = AtomicU64::new(0);

/// Twelve hexadecimal digits that stand for a version of a file: its path, size and time of
/// modification. The same as in the TypeScript app, so its caches stay valid.
pub fn file_key(path: &Path) -> io::Result<String> {
    let metadata = fs::metadata(path)?;
    let modified = metadata.mtime() as f64 * 1000.0 + metadata.mtime_nsec() as f64 / 1e6;
    let text = format!(
        "{}\0{}\0{}",
        path.display(),
        metadata.len(),
        number::to_text(modified)
    );
    Ok(key_of(&text))
}

/// The key of pictures that were toned down from HDR.
pub(crate) fn tone_mapped(key: &str) -> String {
    key_of(&format!("{key}\0sdr"))
}

/// The key of the JPEGs made of a video. The TypeScript app writes the colours of HD into them as
/// if they were those of SD, so its own have other names.
pub(crate) fn drawn_of_video(key: &str) -> String {
    key_of(&format!("{key}\0jpeg"))
}

fn key_of(text: &str) -> String {
    let digest = Sha1::digest(text.as_bytes());
    let hexadecimal: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    hexadecimal[..KEY_LENGTH].into()
}

/// The files of one kind made for one media: `<folder>/<id>--<key>.<extension>`.
pub(crate) struct Cached<'a> {
    /// `<project>/.cache/<kind>`
    pub folder: PathBuf,
    pub id: &'a str,
    pub key: &'a str,
    pub extension: &'static str,
}

impl Cached<'_> {
    pub fn path(&self) -> PathBuf {
        self.folder.join(self.name())
    }

    pub fn name(&self) -> String {
        format!("{}--{}.{}", self.id, self.key, self.extension)
    }

    pub fn read(&self) -> Option<Vec<u8>> {
        fs::read(self.find()?).ok()
    }

    /// Where the file really is, unless it is a link that leads out of the folder.
    pub fn find(&self) -> Option<PathBuf> {
        let real = fs::canonicalize(self.path()).ok()?;
        let folder = fs::canonicalize(&self.folder).ok()?;
        real.starts_with(folder).then_some(real)
    }

    /// A name beside the file to write to before `publish`.
    pub fn temporary(&self) -> io::Result<PathBuf> {
        let project = self.folder.ancestors().nth(2).unwrap_or(&self.folder);
        let folder = folder_in_project(project, &self.folder)?;
        let write = WRITES.fetch_add(1, Ordering::Relaxed);
        let process = std::process::id();
        Ok(folder.join(format!(
            ".{}.tmp-{process}-{write}.{}",
            self.name(),
            self.extension
        )))
    }

    /// Puts the finished file in its place, so that nobody reads half of one, and removes those of
    /// older versions of the media.
    pub fn publish(&self, temporary: &Path) -> io::Result<()> {
        fs::rename(temporary, self.path())?;
        self.remove_others();
        Ok(())
    }

    fn remove_others(&self) {
        let own = self.name();
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name != OsStr::new(&own) && self.is_version(&name) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Whether a file belongs to this id, and not to one that merely begins the same way.
    fn is_version(&self, name: &OsStr) -> bool {
        let key = name
            .to_str()
            .and_then(|name| name.strip_prefix(self.id)?.strip_prefix("--"))
            .and_then(|name| name.strip_suffix(self.extension)?.strip_suffix('.'));
        key.is_some_and(|key| {
            key.len() == KEY_LENGTH
                && key
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_older_versions_of_the_same_media_go() {
        let folder = tempfile::tempdir().unwrap();
        let cached = |id, key| Cached {
            folder: folder.path().join(".cache/thumbs"),
            id,
            key,
            extension: "jpg",
        };
        let write = |cached: &Cached, text: &str| {
            let temporary = cached.temporary().unwrap();
            fs::write(&temporary, text).unwrap();
            cached.publish(&temporary).unwrap();
        };
        write(&cached("m-a", "000000000000"), "old");
        write(&cached("m-a--b", "000000000000"), "other");
        fs::write(folder.path().join(".cache/thumbs/m-a--notes.jpg"), "mine").unwrap();
        write(&cached("m-a", "111111111111"), "new");
        assert_eq!(cached("m-a", "000000000000").read(), None);
        assert_eq!(cached("m-a", "111111111111").read().unwrap(), b"new");
        assert_eq!(cached("m-a--b", "000000000000").read().unwrap(), b"other");
        assert_eq!(
            fs::read_dir(folder.path().join(".cache/thumbs"))
                .unwrap()
                .count(),
            3
        );
    }

    #[test]
    fn nothing_is_written_through_a_link_out_of_the_project() {
        for link in [".cache", ".cache/thumbs"] {
            let root = tempfile::tempdir().unwrap();
            let [project, elsewhere] = ["a.uncut", "elsewhere"].map(|name| root.path().join(name));
            fs::create_dir_all(project.join(link).parent().unwrap()).unwrap();
            fs::create_dir(&elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere, project.join(link)).unwrap();
            let cached = Cached {
                folder: project.join(".cache/thumbs"),
                id: "m",
                key: "000000000000",
                extension: "jpg",
            };
            assert!(cached.temporary().is_err(), "{link}");
            assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
        }
    }

    #[test]
    fn a_link_out_of_the_folder_is_not_read() {
        let folder = tempfile::tempdir().unwrap();
        let secret = folder.path().join("secret");
        fs::write(&secret, "secret").unwrap();
        let cached = Cached {
            folder: folder.path().join("waveforms"),
            id: "m",
            key: "000000000000",
            extension: "json",
        };
        fs::create_dir(&cached.folder).unwrap();
        std::os::unix::fs::symlink(&secret, cached.path()).unwrap();
        assert_eq!(cached.read(), None);
    }
}

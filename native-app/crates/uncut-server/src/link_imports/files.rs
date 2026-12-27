//! The files of a download, in the project's `media/links`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::paths::name_of;
use crate::whole_files::link_new;

const UNFINISHED: [&str; 3] = [".part", ".ytdl", ".temp"];

/// Where one download goes, under a name that no other file has.
#[derive(Clone, Debug)]
pub struct Landing {
    pub folder: PathBuf,
    pub stem: String,
}

impl Landing {
    /// The folder may not lead out of the project.
    pub fn in_project(project: &Path, stem: String) -> Result<Self, String> {
        let make = || {
            let folder = project.join("media").join("links");
            fs::create_dir_all(&folder)?;
            Ok((folder.canonicalize()?, project.canonicalize()?))
        };
        let (folder, project) = make().map_err(|error: io::Error| error.to_string())?;
        if folder == project || !folder.starts_with(&project) {
            return Err("The project's media/links folder points outside the project.".into());
        }
        Ok(Self { folder, stem })
    }

    /// The finished file: the one that was named, if it is one of these, or the only one there is.
    pub fn finished(&self, named: Option<&str>) -> Option<PathBuf> {
        let named = named.and_then(|named| self.folder.join(named).canonicalize().ok());
        let is_ours = |file: &PathBuf| file.parent() == Some(&self.folder) && self.is_whole(file);
        if let Some(named) = named.filter(is_ours) {
            return Some(named);
        }
        let mut whole = self.files().into_iter();
        let mut whole = whole
            .by_ref()
            .filter(|file| self.is_whole(file) && !is_a_track(file));
        let only = whole.next()?;
        whole.next().is_none().then_some(only)
    }

    /// Gives a finished file its name, or one with a number when another file has it.
    pub fn name(&self, finished: PathBuf, stem: &str) -> PathBuf {
        let extension = finished.extension().unwrap_or_default();
        let extension = extension.to_string_lossy().to_lowercase();
        let ending = if extension.is_empty() {
            extension
        } else {
            format!(".{extension}")
        };
        let mut number = 1;
        loop {
            let name = match number {
                1 => format!("{stem}{ending}"),
                number => format!("{stem} {number}{ending}"),
            };
            let target = self.folder.join(name);
            match link_new(&finished, &target) {
                Ok(true) => {
                    let _ = fs::remove_file(&finished);
                    return target;
                }
                Ok(false) => number += 1,
                Err(_) => return finished,
            }
        }
    }

    /// Everything that the download left.
    pub fn clear(&self) {
        for file in self.files() {
            let is_folder = fs::symlink_metadata(&file).is_ok_and(|it| it.is_dir());
            let removed = if is_folder {
                fs::remove_dir_all(&file)
            } else {
                fs::remove_file(&file)
            };
            if let Err(error) = removed {
                tracing::warn!("a part of a download stays: {error}");
            }
        }
    }

    fn files(&self) -> Vec<PathBuf> {
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let files = files.map(|file| file.path());
        files.filter(|file| self.is_ours(file)).collect()
    }

    fn is_ours(&self, file: &Path) -> bool {
        let name = name_of(file);
        let rest = name.strip_prefix(&self.stem);
        rest.is_some_and(|rest| rest.starts_with('.'))
    }

    fn is_whole(&self, file: &Path) -> bool {
        let name = name_of(file);
        self.is_ours(file)
            && !UNFINISHED.iter().any(|ending| name.ends_with(ending))
            && fs::symlink_metadata(file).is_ok_and(|it| it.is_file())
    }
}

/// Whether it is the picture or the sound alone, as in "link.f137.mp4".
fn is_a_track(file: &Path) -> bool {
    let name = name_of(file);
    let mut parts = name.split('.').skip(1).collect::<Vec<_>>();
    parts.pop();
    let is_number =
        |digits: &str| !digits.is_empty() && digits.bytes().all(|it| it.is_ascii_digit());
    let mut parts = parts.iter();
    parts.any(|part| part.strip_prefix('f').is_some_and(is_number))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bench {
        _root: tempfile::TempDir,
        landing: Landing,
    }

    impl Bench {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let landing = Landing::in_project(root.path(), "link-1".into()).unwrap();
            Self {
                _root: root,
                landing,
            }
        }

        fn put(&self, name: &str) -> PathBuf {
            let file = self.landing.folder.join(name);
            fs::write(&file, name).unwrap();
            file
        }
    }

    #[test]
    fn a_named_file_counts_only_when_it_is_of_this_download() {
        let bench = Bench::new();
        bench.put("link-1.mp4.part");
        let other = bench.put("holiday.mp4");
        let finished = |named| bench.landing.finished(named);
        assert_eq!(finished(None), None);
        for named in [
            "holiday.mp4",
            other.to_str().unwrap(),
            "../../project.json",
            "/etc/passwd",
            "link-1.mp4.part",
        ] {
            assert_eq!(finished(Some(named)), None, "{named}");
        }
        std::os::unix::fs::symlink(&other, bench.landing.folder.join("link-1.lnk")).unwrap();
        assert_eq!(finished(Some("link-1.lnk")), None);
        let made = bench.put("link-1.mp4");
        assert_eq!(finished(Some("link-1.mp4")), Some(made.clone()));
        assert_eq!(finished(Some("holiday.mp4")), Some(made.clone()));
        bench.put("link-1.f137.mp4");
        assert_eq!(finished(None), Some(made));
        bench.put("link-1.webm");
        assert_eq!(finished(None), None);
    }

    #[test]
    fn a_file_never_takes_the_place_of_another() {
        let bench = Bench::new();
        let there = bench.put("Sunset.mp4");
        let named = bench.landing.name(bench.put("link-1.MP4"), "Sunset");
        assert_eq!(name_of(&named), "Sunset 2.mp4");
        assert_eq!(fs::read_to_string(there).unwrap(), "Sunset.mp4");
        bench.put("link-1.mp4.part");
        bench.put("link-12.mp4");
        bench.landing.clear();
        assert_eq!(fs::read_dir(&bench.landing.folder).unwrap().count(), 3);
    }

    #[test]
    fn a_folder_that_leads_out_of_the_project_is_refused() {
        let (root, away) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::os::unix::fs::symlink(away.path(), root.path().join("media")).unwrap();
        let refused = Landing::in_project(root.path(), "link-1".into()).unwrap_err();
        assert!(refused.contains("points outside the project"));
    }
}

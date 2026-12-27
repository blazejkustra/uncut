use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::paths::real;
use crate::whole_files::{have_same_bytes, hidden_copy, link_new};

const MOST_WITH_ONE_NAME: usize = 999;
const DEEPEST: usize = 40;

/// The file that a project uses for a media of another one.
#[derive(Debug, PartialEq, Eq)]
pub struct Reused {
    pub path: PathBuf,
    pub is_copy: bool,
}

/// A file in the folder of another project, or among what the cache may lose, is copied into
/// `media/imports`. Any other file stays where it is.
pub fn reuse(file: &Path, project: &Path) -> io::Result<Reused> {
    let (file, project) = (real(file), real(project));
    let is_scratch = file.starts_with(project.join(".cache").join("work"));
    let is_of_another = || project_around(&file).is_some_and(|other| real(&other) != project);
    if !is_scratch && !is_of_another() {
        return Ok(Reused {
            path: file,
            is_copy: false,
        });
    }
    let folder = project.join("media").join("imports");
    fs::create_dir_all(&folder)?;
    let folder = folder.canonicalize()?;
    if !folder.starts_with(&project) {
        return Err(io::Error::other(
            "the project's media/imports folder points outside the project",
        ));
    }
    let mut part = None;
    for number in 1..=MOST_WITH_ONE_NAME {
        let target = folder.join(numbered(&file, number));
        if fs::symlink_metadata(&target).is_err() {
            let part = match &part {
                Some(part) => part,
                None => part.insert(hidden_copy(&file, &folder)?),
            };
            if link_new(part, &target)? {
                return Ok(Reused {
                    path: target,
                    is_copy: true,
                });
            }
        }
        if have_same_bytes(&file, &target).unwrap_or_default() {
            return Ok(Reused {
                path: target,
                is_copy: true,
            });
        }
    }
    Err(io::Error::other(
        "Too many copies with that name in media/imports.",
    ))
}

/// "take.mp4", "take 2.mp4"
fn numbered(file: &Path, number: usize) -> PathBuf {
    let stem = file.file_stem().unwrap_or_default().to_owned();
    let mut name = stem;
    if number > 1 {
        name.push(format!(" {number}"));
    }
    if let Some(extension) = file.extension() {
        name.push(".");
        name.push(extension);
    }
    PathBuf::from(name)
}

/// The project that a file is in the folder of.
fn project_around(file: &Path) -> Option<PathBuf> {
    let is_project = |folder: &&Path| {
        let extension = folder.extension();
        extension.is_some_and(|extension| extension.eq_ignore_ascii_case("uncut"))
    };
    let mut folders = file.ancestors().skip(1).take(DEEPEST);
    let folder = folders.find(is_project)?;
    let has_project = folder.join("project.json").exists();
    has_project.then(|| folder.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(root: &Path, name: &str) -> PathBuf {
        let folder = root.join(name);
        fs::create_dir_all(folder.join("media")).unwrap();
        fs::write(folder.join("project.json"), "{}").unwrap();
        folder.canonicalize().unwrap()
    }

    #[test]
    fn only_files_of_other_projects_and_of_the_cache_are_copied_and_each_once() {
        let root = tempfile::tempdir().unwrap();
        let (here, other) = (
            project(root.path(), "a.uncut"),
            project(root.path(), "b.uncut"),
        );
        let outside = root.path().canonicalize().unwrap().join("clip.mp4");
        let its = other.join("media/take.mp4");
        fs::write(&outside, "clip").unwrap();
        fs::write(&its, "take").unwrap();
        let stays = reuse(&outside, &here).unwrap();
        assert_eq!((stays.path, stays.is_copy), (outside, false));

        let first = reuse(&its, &here).unwrap();
        assert_eq!(first.path, here.join("media/imports/take.mp4"));
        assert!(first.is_copy);
        assert_eq!(reuse(&its, &here).unwrap(), first);

        fs::write(&its, "eeee").unwrap();
        let second = reuse(&its, &here).unwrap();
        assert_eq!(second.path, here.join("media/imports/take 2.mp4"));
        assert_eq!(fs::read_to_string(first.path).unwrap(), "take");

        let work = here.join(".cache/work");
        fs::create_dir_all(&work).unwrap();
        fs::write(work.join("piece.mp4"), "piece").unwrap();
        assert!(reuse(&work.join("piece.mp4"), &here).unwrap().is_copy);
        let names = fs::read_dir(here.join("media/imports")).unwrap().flatten();
        assert_eq!(names.count(), 3, "no hidden parts are left");
    }

    #[test]
    fn a_link_out_of_the_project_is_not_followed_when_copying() {
        let root = tempfile::tempdir().unwrap();
        let (here, other) = (
            project(root.path(), "a.uncut"),
            project(root.path(), "b.uncut"),
        );
        let its = other.join("media/take.mp4");
        fs::write(&its, "take").unwrap();
        let away = root.path().join("away");
        fs::create_dir(&away).unwrap();
        std::os::unix::fs::symlink(&away, here.join("media/imports")).unwrap();
        assert!(reuse(&its, &here).is_err());
        assert_eq!(fs::read_dir(away).unwrap().count(), 0);
    }
}

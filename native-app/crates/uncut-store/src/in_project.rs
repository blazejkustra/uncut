//! Where Uncut writes in a project. A project may come from someone else with links in it, so each
//! write is refused when its real place is outside the project's real folder.

use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::{fmt, fs};

use crate::atomic::write_atomic;

/// What Uncut writes while a project is open. A project in which one of them leads out isn't opened.
const OWN_FILES: [&str; 5] = [
    "project.json",
    ".cache",
    ".cache/open.lock",
    ".cache/open.wanted",
    ".cache/pending-revision.json",
];

/// SQLite opens the last two by itself, and follows links.
const HISTORY_FILES: [&str; 4] = [
    "history.db",
    "history.db-wal",
    "history.db-shm",
    "history.db-journal",
];

/// Behind the `io::Error` of a refused write. Its text is for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeadsOut {
    name: PathBuf,
}

impl LeadsOut {
    pub fn is_why(error: &io::Error) -> bool {
        error.get_ref().is_some_and(|error| error.is::<Self>())
    }
}

impl fmt::Display for LeadsOut {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            to,
            "\"{}\" leads out of the project through a link, so Uncut doesn't write there. Put the file or folder itself in the project.",
            self.name.display()
        )
    }
}

impl std::error::Error for LeadsOut {}

/// The real place of a file or folder in the project, which needn't be there yet. `name` is
/// relative to the project, or a whole path in it.
pub fn place_in_project(project: &Path, name: impl AsRef<Path>) -> io::Result<PathBuf> {
    let (real_project, name) = (fs::canonicalize(project)?, name.as_ref());
    match real_place(&project.join(name))? {
        Some(place) if place != real_project && place.starts_with(&real_project) => Ok(place),
        _ => {
            let name = name.strip_prefix(project).unwrap_or(name);
            Err(io::Error::other(LeadsOut { name: name.into() }))
        }
    }
}

/// For a place that somebody chose for a file, which may be anywhere. One in the project has to stay
/// there, also when the project is reached through a link.
pub fn check_chosen_place(project: &Path, file: &Path) -> io::Result<()> {
    let real_project = fs::canonicalize(project)?;
    let is_project = |folder: &&Path| fs::canonicalize(folder).is_ok_and(|it| it == real_project);
    match file.ancestors().skip(1).find(is_project) {
        Some(project) => place_in_project(project, file).map(drop),
        None => Ok(()),
    }
}

/// A folder of the project, made when it isn't there.
pub fn folder_in_project(project: &Path, name: impl AsRef<Path>) -> io::Result<PathBuf> {
    let folder = place_in_project(project, name)?;
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// `write_atomic` for a file of the project. Its folder is made when it isn't there.
pub fn write_in_project(project: &Path, name: impl AsRef<Path>, text: &str) -> io::Result<()> {
    let file = place_in_project(project, name)?;
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    write_atomic(&file, text)
}

/// Writes a file that isn't there yet, and says where it is. Fails when something has its name.
pub fn new_file_in_project(
    project: &Path,
    name: impl AsRef<Path>,
    bytes: &[u8],
) -> io::Result<PathBuf> {
    let file = place_in_project(project, name)?;
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let written = File::create_new(&file)?.write_all(bytes);
    if let Err(error) = written {
        let _ = fs::remove_file(&file);
        return Err(error);
    }
    Ok(file)
}

pub(crate) fn check_own_files(project: &Path) -> io::Result<()> {
    check(project, &OWN_FILES)?;
    check_history_files(project)
}

pub(crate) fn check_history_files(project: &Path) -> io::Result<()> {
    check(project, &HISTORY_FILES)
}

fn check(project: &Path, names: &[&str]) -> io::Result<()> {
    let mut names = names.iter();
    names.try_for_each(|name| place_in_project(project, name).map(drop))
}

/// None when a link on the way can't be followed: what is written there would land where it points.
fn real_place(path: &Path) -> io::Result<Option<PathBuf>> {
    match fs::canonicalize(path) {
        Ok(real) => return Ok(Some(real)),
        Err(_) if path.is_symlink() => return Ok(None),
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        Err(_) => {}
    }
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(None);
    };
    Ok(real_place(folder)?.map(|folder| folder.join(name)))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use tempfile::TempDir;

    use super::*;

    struct Room {
        root: TempDir,
        project: PathBuf,
        elsewhere: PathBuf,
    }

    impl Room {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let [project, elsewhere] = ["a.uncut", "elsewhere"].map(|name| root.path().join(name));
            fs::create_dir(&project).unwrap();
            fs::create_dir(&elsewhere).unwrap();
            fs::write(elsewhere.join("mine.txt"), "mine").unwrap();
            Self {
                root,
                project,
                elsewhere,
            }
        }

        fn is_untouched(&self) -> bool {
            let mut names = fs::read_dir(&self.elsewhere).unwrap();
            let only = names.next().is_some() && names.next().is_none();
            only && fs::read_to_string(self.elsewhere.join("mine.txt")).unwrap() == "mine"
        }
    }

    fn is_refused<T>(result: io::Result<T>) -> bool {
        result.is_err_and(|error| LeadsOut::is_why(&error))
    }

    #[test]
    fn a_file_is_written_with_the_folders_it_needs() {
        let room = Room::new();
        write_in_project(&room.project, ".cache/a/b.json", "one").unwrap();
        let whole = room.project.join(".cache/a/b.json");
        assert_eq!(fs::read_to_string(&whole).unwrap(), "one");
        write_in_project(&room.project, &whole, "two").unwrap();
        assert_eq!(fs::read_to_string(&whole).unwrap(), "two");
        let again = new_file_in_project(&room.project, &whole, b"three").unwrap_err();
        assert_eq!(again.kind(), ErrorKind::AlreadyExists);
        let new = new_file_in_project(&room.project, ".cache/c/d", b"four").unwrap();
        assert_eq!(fs::read(new).unwrap(), b"four");
    }

    #[test]
    fn nothing_is_written_through_a_link_that_leads_out() {
        let room = Room::new();
        let project = &room.project;
        symlink(room.elsewhere.join("mine.txt"), project.join("file")).unwrap();
        symlink(room.elsewhere.join("new.txt"), project.join("gone")).unwrap();
        symlink(&room.elsewhere, project.join("folder")).unwrap();
        symlink("../elsewhere", project.join("near")).unwrap();
        symlink("folder/deeper", project.join("two")).unwrap();
        symlink("circle", project.join("circle")).unwrap();
        for name in [
            "file",
            "gone",
            "folder/new.txt",
            "folder/a/b/new.txt",
            "near/new.txt",
            "two/new.txt",
            "circle",
            "../elsewhere/new.txt",
            "new/../../elsewhere/new.txt",
        ] {
            assert!(is_refused(write_in_project(project, name, "x")), "{name}");
            assert!(
                is_refused(new_file_in_project(project, name, b"x")),
                "{name}"
            );
        }
        assert!(is_refused(folder_in_project(project, "folder/a")));
        assert!(is_refused(folder_in_project(project, "")));
        let outside = room.elsewhere.join("new.txt");
        assert!(is_refused(write_in_project(project, outside, "x")));
        assert!(room.is_untouched());
    }

    #[test]
    fn a_link_inside_the_project_and_a_link_to_it_are_fine() {
        let room = Room::new();
        fs::create_dir(room.project.join("real")).unwrap();
        symlink("real", room.project.join("folder")).unwrap();
        let link = room.root.path().join("link.uncut");
        symlink(&room.project, &link).unwrap();
        write_in_project(&link, "folder/a.txt", "a").unwrap();
        write_in_project(&link, link.join("b.txt"), "b").unwrap();
        assert!(room.project.join("real/a.txt").is_file());
        assert!(room.project.join("b.txt").is_file());
    }

    #[test]
    fn a_chosen_place_in_the_project_stays_in_it() {
        let room = Room::new();
        let link = room.root.path().join("link.uncut");
        symlink(&room.project, &link).unwrap();
        symlink(&room.elsewhere, room.project.join("exports")).unwrap();
        for project in [&room.project, &link] {
            let check = |file: PathBuf| check_chosen_place(&room.project, &file);
            assert!(check(project.join("film.mp4")).is_ok());
            assert!(is_refused(check(project.join("exports/film.mp4"))));
        }
        let outside = room.root.path().join("film.mp4");
        symlink(room.elsewhere.join("film.mp4"), &outside).unwrap();
        assert!(check_chosen_place(&room.project, &outside).is_ok());
    }

    #[test]
    fn the_refusal_names_the_file() {
        let room = Room::new();
        symlink(&room.elsewhere, room.project.join("graphics")).unwrap();
        let whole = room.project.join("graphics/a.js");
        for name in [Path::new("graphics/a.js"), &whole] {
            let error = write_in_project(&room.project, name, "x").unwrap_err();
            assert_eq!(
                error.to_string(),
                "\"graphics/a.js\" leads out of the project through a link, so Uncut doesn't write there. Put the file or folder itself in the project."
            );
        }
    }
}

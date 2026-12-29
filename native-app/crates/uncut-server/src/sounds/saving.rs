//! Sounds on their way into a project's own `media` folder.

use std::fs::Permissions;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;
use uncut_compat::text::{decomposed_to_plain, first_units};
use uncut_compat::trouble;
use uncut_store::{LeadsOut, folder_in_project};

use crate::paths::name_of;
use crate::whole_files::{have_same_bytes, link_new};

const MOST_WITH_ONE_NAME: usize = 99;
const SOUND_ENDINGS: [&str; 7] = ["wav", "mp3", "aif", "aiff", "flac", "ogg", "m4a"];

/// The folder of the project.
pub struct MediaFolder(PathBuf);

pub enum NoFolder {
    /// It leads somewhere else.
    Outside,
    Failed(io::Error),
}

pub enum NotSaved {
    /// Too many other files have this name.
    NamesTaken,
    Failed(io::Error),
}

impl MediaFolder {
    pub fn of(project: &Path) -> Result<Self, NoFolder> {
        let folder = folder_in_project(project, "media").map_err(|error| {
            if LeadsOut::is_why(&error) {
                NoFolder::Outside
            } else {
                NoFolder::Failed(error)
            }
        });
        folder.map(Self)
    }

    /// A hidden file for a sound that isn't whole yet. Gone when it is dropped.
    pub fn part(&self, stem: &str, extension: &str) -> io::Result<NamedTempFile> {
        let mut part = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            part.permissions(Permissions::from_mode(0o666));
        }
        part.prefix(&format!(".{stem}."))
            .suffix(&format!(".part.{extension}"))
            .tempfile_in(&self.0)
    }

    /// Gives a whole file its name, or one with a number when another file has it. The same sound
    /// from before is used again. Answers with the path in the project.
    pub fn save(
        &self,
        part: &NamedTempFile,
        stem: &str,
        extension: &str,
    ) -> Result<String, NotSaved> {
        for number in 1..=MOST_WITH_ONE_NAME {
            let name = match number {
                1 => format!("{stem}.{extension}"),
                number => format!("{stem}-{number}.{extension}"),
            };
            let target = self.0.join(&name);
            let is_new = link_new(part.path(), &target).map_err(NotSaved::Failed)?;
            if is_new || have_same_bytes(part.path(), &target).map_err(NotSaved::Failed)? {
                return Ok(format!("media/{name}"));
            }
        }
        Err(NotSaved::NamesTaken)
    }

    /// Copies a file into the folder. The text says what went wrong.
    pub fn copy(&self, mut from: impl Read, stem: &str, extension: &str) -> Result<String, String> {
        let file = format!("{stem}.{extension}");
        let failed = |error: &io::Error| not_copied(&file, error);
        let mut part = self.part(stem, extension).map_err(|error| failed(&error))?;
        io::copy(&mut from, part.as_file_mut()).map_err(|error| failed(&error))?;
        let saved = self.save(&part, stem, extension);
        saved.map_err(|problem| match problem {
            NotSaved::Failed(error) => failed(&error),
            NotSaved::NamesTaken => format!(
                "The project's media folder already holds {MOST_WITH_ONE_NAME} other files named \
                 like {file}."
            ),
        })
    }
}

fn not_copied(file: &str, error: &io::Error) -> String {
    let why = trouble::reason(error);
    format!("Couldn't copy {file} into the project: {why}.")
}

impl NoFolder {
    pub fn into_problem(self, file: &str) -> String {
        match self {
            Self::Outside => "The project's media folder points outside the project, so the track \
                              wasn't copied."
                .into(),
            Self::Failed(error) => not_copied(file, &error),
        }
    }
}

/// A file name of the title and the creator: "deep-whoosh-1-kinoton".
pub fn stem_of(title: &str, creator: &str) -> String {
    let title = first_units(&slug(title), 48);
    let creator = first_units(&slug(creator), 24);
    let parts = [title.as_str(), creator.as_str()].into_iter();
    let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    let stem = parts.join("-");
    let stem = stem.trim_end_matches('-');
    if stem.is_empty() { "sound" } else { stem }.to_owned()
}

fn slug(text: &str) -> String {
    let is_accent = |letter: &char| ('\u{300}'..='\u{36f}').contains(letter);
    let plain: String = decomposed_to_plain(text)
        .chars()
        .filter(|letter| !is_accent(letter))
        .collect();
    let plain = plain.to_lowercase();
    let named = plain.rsplit_once('.');
    let named = named.filter(|(_, ending)| SOUND_ENDINGS.contains(ending));
    let name = named.map_or(plain.as_str(), |(name, _)| name);
    let words = name.split(|letter: char| !letter.is_ascii_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join("-")
}

/// "mp3" of a file's path, in lower case. Empty without one.
pub fn extension_of(path: &Path) -> String {
    let name = name_of(path);
    let extension = Path::new(&name).extension().unwrap_or_default();
    extension.to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap().flatten();
        let mut names: Vec<_> = entries.map(|entry| name_of(&entry.path())).collect();
        names.sort();
        names
    }

    fn folder_of(project: &Path) -> MediaFolder {
        MediaFolder::of(project).unwrap_or_else(|_| panic!("a folder"))
    }

    #[test]
    fn names_are_plain_and_short() {
        assert_eq!(
            stem_of("Deep Whoosh #1.wav", "Kinoton"),
            "deep-whoosh-1-kinoton"
        );
        assert_eq!(stem_of("", ""), "sound");
        assert_eq!(stem_of("Été ﬁn", "Ærø"), "ete-fin-r");
        assert_eq!(stem_of("../../etc/passwd", "/"), "etc-passwd");
        assert_eq!(stem_of("..", "\u{0}\n"), "sound");
        assert_eq!(stem_of(&"a".repeat(9000), &"b".repeat(9000)).len(), 73);
        assert_eq!(
            stem_of(&format!("{} b", "a".repeat(47)), ""),
            "a".repeat(47)
        );
    }

    #[test]
    fn the_same_sound_is_kept_once_and_another_gets_a_number() {
        let project = tempfile::tempdir().unwrap();
        let folder = folder_of(project.path());
        for (bytes, path) in [
            ("one", "media/a.mp3"),
            ("two", "media/a-2.mp3"),
            ("one", "media/a.mp3"),
            ("two", "media/a-2.mp3"),
        ] {
            let saved = folder.copy(bytes.as_bytes(), "a", "mp3");
            assert_eq!(saved.as_deref(), Ok(path));
        }
        assert_eq!(names(&project.path().join("media")), ["a-2.mp3", "a.mp3"]);
    }

    #[test]
    fn a_hundredth_file_of_one_name_is_refused_and_leaves_nothing() {
        let project = tempfile::tempdir().unwrap();
        let folder = folder_of(project.path());
        for number in 1..100_u8 {
            folder.copy([number].as_slice(), "a", "mp3").unwrap();
        }
        let problem = folder.copy([100].as_slice(), "a", "mp3").unwrap_err();
        assert!(
            problem.contains("already holds 99 other files"),
            "{problem}"
        );
        assert_eq!(names(&project.path().join("media")).len(), 99);
    }

    #[test]
    fn a_part_that_is_dropped_leaves_nothing() {
        let project = tempfile::tempdir().unwrap();
        let folder = folder_of(project.path());
        let part = folder.part("a", "mp3").unwrap();
        assert!(name_of(part.path()).starts_with(".a."));
        assert_eq!(extension_of(part.path()), "mp3");
        drop(part);
        assert_eq!(names(&project.path().join("media")), [""; 0]);
    }

    #[test]
    fn a_media_folder_that_leads_out_of_the_project_is_refused() {
        let (project, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for place in [outside.path(), project.path()] {
            let link = project.path().join("media");
            symlink(place, &link).unwrap();
            let folder = MediaFolder::of(project.path());
            assert!(matches!(folder, Err(NoFolder::Outside)));
            fs::remove_file(link).unwrap();
        }
        assert_eq!(names(outside.path()), [""; 0]);
    }
}

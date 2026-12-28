//! What was seen in footage: mattes and faces, made in the background, kept with the project and
//! read by the preview and by exports alike.

mod boxes;
mod matte_file;
mod shelf;
mod steady;

use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use uncut_core::vision::Need;
use uncut_store::folder_in_project;

pub use boxes::{read_faces, read_leads, read_people, write_faces, write_leads, write_people};
pub use matte_file::{MatteFile, MatteWriter};
pub use shelf::Shelf;
pub use steady::{Shot, Steady};

const FOLDER: &str = ".cache/vision";
/// The faces of a video that isn't longer are looked for in all of it, so that each keeps its
/// number however the clip is trimmed.
const WHOLE_STEPS: u32 = 90;

static WRITES: AtomicU64 = AtomicU64::new(0);

/// The files about one version of a media.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenFiles {
    pub project: PathBuf,
    pub media: String,
    /// `uncut_media::file_key` of the footage.
    pub key: String,
}

impl SeenFiles {
    pub fn folder(project: &Path) -> PathBuf {
        project.join(FOLDER)
    }

    fn place(&self, rest: &str) -> PathBuf {
        let name = format!("{}--{}.{rest}", self.media, self.key);
        Self::folder(&self.project).join(name)
    }

    /// The mattes of one step of the footage.
    pub fn mattes(&self, needs: Need, step: u32) -> PathBuf {
        self.place(&format!("{}.{step}.matte", name_of(needs)))
    }

    /// The steps whose mattes aren't there yet, one stretch after another.
    pub fn missing_mattes(&self, needs: Need, steps: &[Range<u32>]) -> Vec<Range<u32>> {
        let mut missing: Vec<Range<u32>> = Vec::new();
        for step in steps.iter().cloned().flatten() {
            if self.mattes(needs, step).exists() {
                continue;
            }
            match missing.last_mut() {
                Some(last) if last.end == step => last.end += 1,
                _ => missing.push(step..step + 1),
            }
        }
        missing
    }

    pub fn faces(&self, steps: &Range<u32>) -> PathBuf {
        self.place(&format!("faces.{}-{}.json", steps.start, steps.end))
    }

    pub fn leads(&self, steps: &Range<u32>) -> PathBuf {
        self.place(&format!("lead.{}-{}.json", steps.start, steps.end))
    }

    pub fn people(&self, steps: &Range<u32>) -> PathBuf {
        self.place(&format!("people.{}-{}.json", steps.start, steps.end))
    }

    /// Every file of faces that is there, and the steps it covers.
    pub fn known_faces(&self) -> Vec<(Range<u32>, PathBuf)> {
        self.known("faces")
    }

    pub fn known_people(&self) -> Vec<(Range<u32>, PathBuf)> {
        self.known("people")
    }

    fn known(&self, what: &str) -> Vec<(Range<u32>, PathBuf)> {
        let entries = fs::read_dir(Self::folder(&self.project));
        let paths = entries
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path());
        let start = format!("{}--{}.{what}.", self.media, self.key);
        let known = paths.filter_map(|path| {
            let name = path.file_name()?.to_str()?;
            let steps = name.strip_prefix(&start)?.strip_suffix(".json")?;
            let (from, to) = steps.split_once('-')?;
            Some((from.parse().ok()?..to.parse().ok()?, path.clone()))
        });
        let mut known: Vec<_> = known.collect();
        known.sort_by_key(|(steps, _)| steps.start);
        known
    }

    /// Puts what `write` makes in its place once it is whole.
    pub fn publish<T>(
        &self,
        place: &Path,
        write: impl FnOnce(&Path) -> io::Result<T>,
    ) -> io::Result<T> {
        let temporary = self.temporary(place)?;
        let written = write(&temporary).and_then(|made| {
            fs::rename(&temporary, place)?;
            Ok(made)
        });
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written
    }

    /// A name beside the file, which `uncut_media::copies_in` knows as unfinished.
    pub fn temporary(&self, place: &Path) -> io::Result<PathBuf> {
        let folder = folder_in_project(&self.project, Self::folder(&self.project))?;
        let name = place.file_name().unwrap_or_default().to_string_lossy();
        let write = WRITES.fetch_add(1, Ordering::Relaxed);
        Ok(folder.join(format!(".{name}.tmp-{}-{write}", std::process::id())))
    }
}

/// The steps to look for faces in, for a clip that shows these of so many.
pub fn face_steps(shown: &Range<u32>, all: u32) -> Range<u32> {
    if all <= WHOLE_STEPS {
        return 0..all;
    }
    shown.clone()
}

/// The media and the version of its file that something was seen in.
pub fn owner_of(name: &str) -> Option<(&str, &str)> {
    let (media, rest) = name.rsplit_once("--")?;
    let (key, _) = rest.split_once('.')?;
    Some((media, key))
}

pub fn name_of(needs: Need) -> &'static str {
    match needs {
        Need::Person => "person",
        Need::Subject => "subject",
        Need::Faces => "faces",
    }
}

pub fn need_called(name: &str) -> Option<Need> {
    let mut all = [Need::Person, Need::Subject, Need::Faces].into_iter();
    all.find(|needs| name_of(*needs) == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_steps_that_nobody_has_seen_are_missing() {
        let project = tempfile::tempdir().unwrap();
        let files = SeenFiles {
            project: project.path().to_owned(),
            media: "m-a".into(),
            key: "0123456789ab".into(),
        };
        let missing = || files.missing_mattes(Need::Person, &[0..3, 5..6]);
        assert_eq!(missing(), [0..3, 5..6]);
        let place = files.mattes(Need::Person, 1);
        files.publish(&place, |to| fs::write(to, "mattes")).unwrap();
        assert_eq!(missing(), [0..1, 2..3, 5..6]);
        let name = place.file_name().unwrap().to_str().unwrap();
        assert_eq!(owner_of(name), Some(("m-a", "0123456789ab")));
        let faces = files.faces(&(2..14));
        files.publish(&faces, |to| fs::write(to, "{}")).unwrap();
        assert_eq!(files.known_faces(), [(2..14, faces)]);
    }
}

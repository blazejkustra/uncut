//! Hands out what was seen, a frame at a time, to whoever draws.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use uncut_core::clip_box::Rect;
use uncut_core::vision::{Faces, Need, STEP_SECONDS};
use uncut_media::{Matte, file_key};

use super::{MatteFile, SeenFiles, read_faces};

/// How long a file is taken to be the same one.
const KEY_LASTS: Duration = Duration::from_secs(1);
const OPEN_FILES: usize = 8;
const FRAMES: usize = 6;

/// Reads from the disk when it has to, which takes a few milliseconds.
#[derive(Default)]
pub struct Shelf(Mutex<Known>);

#[derive(Default)]
struct Known {
    keys: HashMap<PathBuf, (Instant, String)>,
    files: VecDeque<(PathBuf, Arc<MatteFile>)>,
    frames: VecDeque<(PathBuf, usize, Arc<Matte>)>,
    faces: HashMap<PathBuf, Arc<Faces>>,
}

impl Shelf {
    /// `None` when there is no matte of that moment.
    pub fn matte(
        &self,
        (project, media, path): (&Path, &str, &Path),
        needs: Need,
        seconds: f64,
    ) -> Option<Arc<Matte>> {
        let mut known = self.known();
        let files = known.files_of(project, media, path)?;
        let step = (seconds / STEP_SECONDS + 1e-6).floor().max(0.0) as u32;
        known.matte_in(&files.mattes(needs, step), seconds)
    }

    /// The matte of a moment from the file with its step.
    pub fn matte_in(&self, place: &Path, seconds: f64) -> Option<Arc<Matte>> {
        self.known().matte_in(place, seconds)
    }

    pub fn faces_in(&self, place: &Path) -> Option<Arc<Faces>> {
        self.known().faces_in(place)
    }

    /// `None` when nobody has looked for faces there.
    pub fn faces(
        &self,
        (project, media, path): (&Path, &str, &Path),
        seconds: f64,
    ) -> Option<Vec<(u32, Rect)>> {
        let faces = self.all_faces((project, media, path), seconds)?;
        Some(faces.at(seconds))
    }

    /// The faces of the part of a video that this moment is in.
    pub fn all_faces(
        &self,
        (project, media, path): (&Path, &str, &Path),
        seconds: f64,
    ) -> Option<Arc<Faces>> {
        let mut known = self.known();
        let files = known.files_of(project, media, path)?;
        let step = (seconds / STEP_SECONDS + 1e-6).floor().max(0.0) as u32;
        let mut covering = files.known_faces().into_iter();
        let (_, place) = covering.find(|(steps, _)| steps.contains(&step))?;
        known.faces_in(&place)
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Known {
    fn matte_in(&mut self, place: &Path, seconds: f64) -> Option<Arc<Matte>> {
        let file = self.open(place)?;
        let frame = file.frame_at(seconds)?;
        let mut frames = self.frames.iter();
        if let Some((_, _, matte)) = frames.find(|(at, of, _)| *of == frame && at == place) {
            return Some(Arc::clone(matte));
        }
        let matte = file.read(frame);
        let matte = matte.inspect_err(|error| tracing::warn!("{}: {error}", place.display()));
        let matte = Arc::new(matte.ok()?);
        self.frames
            .push_back((place.to_path_buf(), frame, Arc::clone(&matte)));
        if self.frames.len() > FRAMES {
            self.frames.pop_front();
        }
        Some(matte)
    }

    fn faces_in(&mut self, place: &Path) -> Option<Arc<Faces>> {
        if let Some(faces) = self.faces.get(place) {
            return Some(Arc::clone(faces));
        }
        let faces = Arc::new(read_faces(place)?);
        self.faces.insert(place.to_path_buf(), Arc::clone(&faces));
        Some(faces)
    }

    fn files_of(&mut self, project: &Path, media: &str, path: &Path) -> Option<SeenFiles> {
        let known = self.keys.get(path);
        let key = match known.filter(|(since, _)| since.elapsed() < KEY_LASTS) {
            Some((_, key)) => key.clone(),
            None => {
                let key = file_key(path).ok()?;
                let now = (Instant::now(), key.clone());
                self.keys.insert(path.to_path_buf(), now);
                key
            }
        };
        Some(SeenFiles {
            project: project.to_path_buf(),
            media: media.to_owned(),
            key,
        })
    }

    fn open(&mut self, place: &Path) -> Option<Arc<MatteFile>> {
        if let Some((_, file)) = self.files.iter().find(|(known, _)| known == place) {
            return Some(Arc::clone(file));
        }
        let file = Arc::new(MatteFile::open(place).ok()?);
        self.files
            .push_back((place.to_path_buf(), Arc::clone(&file)));
        if self.files.len() > OPEN_FILES {
            self.files.pop_front();
        }
        Some(file)
    }
}

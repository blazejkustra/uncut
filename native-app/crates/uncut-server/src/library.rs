//! Where the files of a project are.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use uncut_analysis::vision::Shelf;
use uncut_core::Envelope;
use uncut_core::clip_box::Rect;
use uncut_core::effects::Cutout;
use uncut_core::source::ReversedRange;
use uncut_engine::MediaLibrary;
use uncut_media::tools::Tools;
use uncut_media::{Cancel, Matte, MediaAddress, find_backwards_copy};
use uncut_model::{Id, Project};

use crate::brand::used;
use crate::levels::Levels;

/// The originals of a project that doesn't change.
pub struct ProjectFiles {
    folder: PathBuf,
    originals: HashMap<Id, PathBuf>,
    levels: Levels,
    seen: Shelf,
}

impl ProjectFiles {
    pub fn new(folder: &Path, project: &Project) -> Self {
        let media = project.media.iter();
        let files = media.map(|media| (media.id.clone(), folder.join(&media.path)));
        Self {
            folder: folder.to_path_buf(),
            originals: files.collect(),
            levels: Levels::default(),
            seen: Shelf::default(),
        }
    }

    /// Measures the levels that a sound needs and no analysis has left behind.
    pub(crate) fn measuring(self, tools: Tools, cancel: Cancel) -> Self {
        Self {
            levels: Levels::measuring(tools, cancel),
            ..self
        }
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn path(&self, media: &Id) -> Option<&Path> {
        self.originals.get(media).map(PathBuf::as_path)
    }
}

/// A file of the project's graphics or a logo of its kit. `None` for a name that leads out of their
/// folder.
pub(crate) fn graphics_file(project: &Path, name: &str) -> Option<PathBuf> {
    if let Some(logo) = name.strip_prefix("brand:") {
        return used::logo(project, logo);
    }
    let mut parts = Path::new(name).components();
    let is_inside = parts.all(|part| matches!(part, Component::Normal(_)));
    is_inside.then(|| project.join("graphics").join(name))
}

/// The font files of a project and of its kit, each in the order of their names.
pub(crate) fn fonts_of(project: &Path) -> Vec<PathBuf> {
    let folder = project.join("fonts");
    let is_own = folder.symlink_metadata().is_ok_and(|found| found.is_dir());
    let entries = is_own.then(|| folder.read_dir().ok()).flatten();
    let files = entries.into_iter().flatten().flatten().filter(|entry| {
        let path = entry.path();
        let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
        let is_font = ending == "ttf" || ending == "otf";
        is_font && entry.file_type().is_ok_and(|kind| kind.is_file())
    });
    let mut files: Vec<_> = files.map(|entry| entry.path()).collect();
    files.sort();
    files.extend(used::fonts(project));
    files
}

impl MediaLibrary for ProjectFiles {
    fn original(&self, media: &Id) -> Option<MediaAddress> {
        self.originals.get(media).cloned().map(MediaAddress::File)
    }

    fn proxy(&self, _: &Id) -> Option<MediaAddress> {
        None
    }

    fn reversed(&self, media: &Id, part: ReversedRange) -> Option<MediaAddress> {
        let (from, to) = (part.from as u64, part.to as u64);
        let copy = find_backwards_copy(&self.folder, media, self.path(media)?, from, to);
        copy.map(MediaAddress::File)
    }

    fn matte(&self, media: &Id, cutout: &Cutout, seconds: f64) -> Option<Arc<Matte>> {
        let of = (&*self.folder, media.as_str(), self.path(media)?);
        self.seen.matte(of, cutout.needs(), seconds)
    }

    fn faces(&self, media: &Id, seconds: f64) -> Option<Vec<(u32, Rect)>> {
        let of = (&*self.folder, media.as_str(), self.path(media)?);
        self.seen.faces(of, seconds)
    }

    fn envelope(&self, media: &Id) -> Option<Arc<Envelope>> {
        self.levels.of(&self.folder, self.path(media)?)
    }

    fn file(&self, name: &str) -> Option<PathBuf> {
        graphics_file(&self.folder, name)
    }

    fn brand_fonts(&self) -> Vec<PathBuf> {
        fonts_of(&self.folder)
    }
}

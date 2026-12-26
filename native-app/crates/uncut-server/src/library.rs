//! Where the files of a project are.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use uncut_core::Envelope;
use uncut_core::clip_box::Rect;
use uncut_core::effects::Cutout;
use uncut_core::source::ReversedRange;
use uncut_engine::MediaLibrary;
use uncut_media::MediaAddress;
use uncut_model::{Id, Project};

/// The originals of a project that doesn't change.
pub struct ProjectFiles(HashMap<Id, PathBuf>);

impl ProjectFiles {
    pub fn new(folder: &Path, project: &Project) -> Self {
        let media = project.media.iter();
        let files = media.map(|media| (media.id.clone(), folder.join(&media.path)));
        Self(files.collect())
    }

    pub fn path(&self, media: &Id) -> Option<&Path> {
        self.0.get(media).map(PathBuf::as_path)
    }
}

impl MediaLibrary for ProjectFiles {
    fn original(&self, media: &Id) -> Option<MediaAddress> {
        self.0.get(media).cloned().map(MediaAddress::File)
    }

    fn proxy(&self, _: &Id) -> Option<MediaAddress> {
        None
    }

    fn reversed(&self, _: &Id, _: ReversedRange) -> Option<MediaAddress> {
        None
    }

    fn matte(&self, _: &Id, _: &Cutout) -> Option<MediaAddress> {
        None
    }

    fn faces(&self, _: &Id, _: f64) -> Option<Vec<(u32, Rect)>> {
        None
    }

    fn envelope(&self, _: &Id) -> Option<Arc<Envelope>> {
        None
    }

    fn file(&self, _: &str) -> Option<PathBuf> {
        None
    }

    fn brand_fonts(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

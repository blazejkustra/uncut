use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use uncut_media::MediaAddress;
use uncut_model::{Id, Media};

use crate::MediaLibrary;
use crate::plan::is_drawing;

/// The texts of a project's SVG files, read again when they change.
#[derive(Default)]
pub struct Drawings {
    by_file: HashMap<PathBuf, (Option<SystemTime>, Arc<str>)>,
    by_media: Arc<HashMap<Id, Arc<str>>>,
}

impl Drawings {
    pub fn by_media(&self) -> Arc<HashMap<Id, Arc<str>>> {
        Arc::clone(&self.by_media)
    }

    /// A file that can't be read is left out.
    pub fn read(&mut self, media: &[Arc<Media>], library: &dyn MediaLibrary) {
        let drawings = media.iter().filter(|media| is_drawing(media));
        let texts = drawings.filter_map(|media| {
            let MediaAddress::File(path) = library.original(&media.id)? else {
                return None;
            };
            Some((media.id.clone(), self.text_of(path)?))
        });
        self.by_media = Arc::new(texts.collect());
    }

    fn text_of(&mut self, path: PathBuf) -> Option<Arc<str>> {
        let changed = std::fs::metadata(&path).ok()?.modified().ok();
        if let Some((known, text)) = self.by_file.get(&path)
            && *known == changed
        {
            return Some(Arc::clone(text));
        }
        let bytes = std::fs::read(&path).ok()?;
        let text: Arc<str> = Arc::from(String::from_utf8_lossy(&bytes));
        self.by_file.insert(path, (changed, Arc::clone(&text)));
        Some(text)
    }
}

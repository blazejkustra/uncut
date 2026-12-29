use std::collections::HashMap;
use std::sync::Arc;

use uncut_media::{Frame, Pixels};

use crate::footage::Footage;
use crate::{Gpu, PlaneImporter, RenderError};

/// The frames of the picture at hand as textures. Those that had to be copied stay for the next
/// picture, because a still shows for many.
pub(crate) struct Imports {
    importer: Box<dyn PlaneImporter>,
    copied: HashMap<usize, Copied>,
    pictures: u64,
}

struct Copied {
    /// Keeps its address from being used for another one.
    frame: Arc<Frame>,
    footage: Footage,
    used: u64,
}

impl Imports {
    pub fn new(importer: Box<dyn PlaneImporter>) -> Self {
        Self {
            importer,
            copied: HashMap::new(),
            pictures: 0,
        }
    }

    pub fn begin(&mut self) {
        let last = self.pictures;
        self.copied.retain(|_, copied| copied.used == last);
        self.pictures += 1;
    }

    pub fn of(&mut self, gpu: &Gpu, frame: &Arc<Frame>) -> Result<Footage, RenderError> {
        let key = Arc::as_ptr(frame).addr();
        if let Some(copied) = self.copied.get_mut(&key) {
            copied.used = self.pictures;
            return Ok(copied.footage.clone());
        }
        let planes = Arc::new(self.importer.import(gpu, frame)?);
        let footage = Footage::new(planes, frame);
        if matches!(frame.pixels, Pixels::Memory(_)) {
            let copied = Copied {
                frame: Arc::clone(frame),
                footage: footage.clone(),
                used: self.pictures,
            };
            debug_assert_eq!(Arc::as_ptr(&copied.frame).addr(), key);
            self.copied.insert(key, copied);
        }
        Ok(footage)
    }

    pub fn clear(&mut self, gpu: &Gpu) {
        self.copied.clear();
        self.importer.flush(gpu);
    }
}

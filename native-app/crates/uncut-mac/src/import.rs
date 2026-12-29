//! Decoded pictures as textures.

use std::sync::Arc;

use uncut_media::{Frame, Pixels};
use uncut_render::{Gpu, PlaneImporter, Planes, RenderError, upload_importer};

use crate::decode::NativePicture;
use crate::metal::{Purpose, TextureCache};

struct NativeImporter {
    cache: TextureCache,
    uploads: Box<dyn PlaneImporter>,
}

/// Shares the memory of VideoToolbox's pictures with the GPU, and uploads all others.
pub fn native_importer(gpu: &Gpu) -> Result<Box<dyn PlaneImporter>, RenderError> {
    Ok(Box::new(NativeImporter {
        cache: TextureCache::new(gpu)?,
        uploads: upload_importer(),
    }))
}

impl PlaneImporter for NativeImporter {
    fn import(&mut self, gpu: &Gpu, frame: &Arc<Frame>) -> Result<Planes, RenderError> {
        let Pixels::Native(native) = &frame.pixels else {
            return self.uploads.import(gpu, frame);
        };
        let native = Arc::clone(native);
        let picture = native.downcast::<NativePicture>().map_err(|_| {
            RenderError::Unsupported("a picture of another system's decoder".to_owned())
        })?;
        self.cache
            .planes(gpu, &picture, frame.layout, Purpose::Read)
    }

    fn flush(&mut self, gpu: &Gpu) {
        self.cache.flush();
        self.uploads.flush(gpu);
    }
}

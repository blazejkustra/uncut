use std::path::PathBuf;
use std::sync::Arc;

use uncut_core::Envelope;
use uncut_core::clip_box::Rect;
use uncut_core::effects::Cutout;
use uncut_core::source::ReversedRange;
use uncut_media::{Matte, MediaAddress};
use uncut_model::Id;

/// Where the project's files are. `uncut-server` implements it, and answers from memory.
pub trait MediaLibrary: Send + Sync {
    fn original(&self, media: &Id) -> Option<MediaAddress>;
    /// Only when it is ready.
    fn proxy(&self, media: &Id) -> Option<MediaAddress>;
    /// The backwards copy of that part. Missing copies draw nothing in the viewer, and the service
    /// layer makes them before an export.
    fn reversed(&self, media: &Id, part: ReversedRange) -> Option<MediaAddress>;
    /// What a cutout keeps at a time in the source. `None` when nobody has looked there yet.
    fn matte(&self, media: &Id, cutout: &Cutout, seconds: f64) -> Option<Arc<Matte>>;
    /// Face ids and boxes at a time in the source, 0 to 1 in the picture. `None` when not analysed.
    fn faces(&self, media: &Id, seconds: f64) -> Option<Vec<(u32, Rect)>>;
    fn envelope(&self, media: &Id) -> Option<Arc<Envelope>>;
    /// A checked name inside `graphics/`, or a `brand:` marker.
    fn file(&self, name: &str) -> Option<PathBuf>;
    fn brand_fonts(&self) -> Vec<PathBuf>;
}

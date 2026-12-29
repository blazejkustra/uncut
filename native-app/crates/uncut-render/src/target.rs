//! Where pictures come from and where they go: the seams a platform fills in.

use std::any::Any;
use std::sync::Arc;

use smallvec::SmallVec;
use uncut_core::clip_box::Rect;
use uncut_media::{Frame, PixelLayout};
use wgpu::{SubmissionIndex, TextureFormat, TextureView};

use crate::{Gpu, RenderError};

/// Where a picture goes.
pub struct Target<'a> {
    pub view: &'a TextureView,
    pub format: TextureFormat,
    pub size: (u32, u32),
    /// The canvas in target pixels. Outside it the letterbox shows.
    pub picture: Rect,
    pub letterbox: [f32; 4],
}

/// sRGB, straight alpha, rows without padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
}

/// The textures of one picture: one, two or three views by its layout.
pub struct Planes {
    pub layout: PixelLayout,
    pub size: (u32, u32),
    pub views: SmallVec<[TextureView; 3]>,
    /// Whatever must outlive the GPU's work.
    pub keep: Option<Arc<dyn Any + Send + Sync>>,
}

/// `Pixels::Native` without a copy in `uncut-mac`, `Pixels::Memory` by upload in this crate.
/// The Mac's importer hands `Memory` frames to the upload one, because stills and pipes send them.
pub trait PlaneImporter: Send {
    fn import(&mut self, gpu: &Gpu, frame: &Arc<Frame>) -> Result<Planes, RenderError>;
    /// Empties caches of finished frames.
    fn flush(&mut self, gpu: &Gpu);
}

/// Buffers an encoder can read: IOSurfaces on the Mac, read back into memory elsewhere.
pub trait OutputPool: Send {
    /// Blocks while all buffers are with the encoder.
    fn acquire(&mut self, gpu: &Gpu) -> Result<Planes, RenderError>;
    /// Waits for that submission and gives the frame for `FrameSink::frame`. In order of `acquire`.
    fn finish(
        &mut self,
        gpu: &Gpu,
        planes: Planes,
        drawn: SubmissionIndex,
    ) -> Result<Arc<Frame>, RenderError>;
}

/// The viewer's layer. Lives on the render thread. `uncut-mac` implements it.
pub trait Presenter: Send + 'static {
    type Drawable: Send + 'static;
    const FORMAT: TextureFormat;
    /// `None` when no drawable came in time: skip this frame. The first call with a new size resizes
    /// the layer.
    fn acquire(&mut self, gpu: &Gpu, size: (u32, u32)) -> Option<Self::Drawable>;
    fn view<'a>(&self, drawable: &'a Self::Drawable) -> &'a TextureView;
    /// Shows it as soon as the submitted work is done.
    fn present(&mut self, gpu: &Gpu, drawable: Self::Drawable);
    /// Commits, waits until scheduled, then presents inside a `CATransaction`. For 100 ms after a
    /// resize.
    fn present_in_transaction(&mut self, gpu: &Gpu, drawable: Self::Drawable);
    /// Commits and waits until scheduled. The main thread presents it, inside GPUI's transaction.
    fn ready_for_main(&mut self, gpu: &Gpu, drawable: Self::Drawable) -> Self::Drawable;
}

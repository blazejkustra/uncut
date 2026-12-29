//! What the camera sees and the microphone hears before a take, and the picture of the source.

use std::sync::Arc;

use gpui::{AppContext as _, Context, RenderImage, Task};
use uncut_media::capture::{CaptureProblem, Listen, Recorder, Shot, Watch};

use super::Recording;
use crate::host::Pixels;
use crate::pictures::picture;

pub const SOURCE_SIZE: (u32, u32) = (640, 400);
const CAMERA_HEIGHT: u32 = 240;
/// How much of the meter falls back in one tick.
const FALL: f32 = 0.88;
const PEAK_FALLS: f32 = 0.985;

/// A device that is open, or opens now.
struct Opened<T: ?Sized> {
    id: String,
    device: Option<Box<T>>,
    /// Ends the opening when the device isn't wanted any more.
    _opening: Task<()>,
}

#[derive(Default)]
pub struct Live {
    camera: Option<Opened<dyn Watch>>,
    microphone: Option<Opened<dyn Listen>>,
    seen: Option<Arc<RenderImage>>,
    source: Option<Arc<RenderImage>>,
    /// Loudest samples, 0 to 1.
    level: f32,
    peak: f32,
}

pub fn pixels(shot: Shot) -> Pixels {
    Pixels {
        width: shot.width,
        height: shot.height,
        bytes: Arc::new(shot.bytes),
    }
}

fn swap(
    kept: &mut Option<Arc<RenderImage>>,
    new: Option<Arc<RenderImage>>,
    cx: &mut Context<Recording>,
) {
    if let Some(before) = std::mem::replace(kept, new) {
        cx.drop_image(before, None);
    }
}

impl Live {
    /// The camera's picture.
    pub fn seen(&self) -> Option<&Arc<RenderImage>> {
        self.seen.as_ref()
    }

    pub fn source(&self) -> Option<&Arc<RenderImage>> {
        self.source.as_ref()
    }

    pub fn level(&self) -> f32 {
        self.level
    }

    pub fn peak(&self) -> f32 {
        self.peak
    }

    pub fn is_open(&self) -> bool {
        self.camera.is_some() || self.microphone.is_some()
    }

    pub(super) fn show_source(&mut self, shot: Option<Pixels>, cx: &mut Context<Recording>) {
        if let Some(new) = shot.and_then(picture) {
            swap(&mut self.source, Some(new), cx);
        }
    }

    pub(super) fn forget_source(&mut self, cx: &mut Context<Recording>) {
        swap(&mut self.source, None, cx);
    }

    pub(super) fn open(
        &mut self,
        recorder: &Arc<dyn Recorder>,
        camera: Option<String>,
        microphone: Option<String>,
        cx: &mut Context<Recording>,
    ) {
        if self.camera.as_ref().map(|it| &it.id) != camera.as_ref() {
            self.camera = camera.map(|id| {
                let recorder = Arc::clone(recorder);
                opening(
                    id,
                    move |id| recorder.watch(id),
                    |live| &mut live.camera,
                    cx,
                )
            });
            swap(&mut self.seen, None, cx);
        }
        if self.microphone.as_ref().map(|it| &it.id) != microphone.as_ref() {
            self.microphone = microphone.map(|id| {
                let recorder = Arc::clone(recorder);
                opening(
                    id,
                    move |id| recorder.listen(id),
                    |live| &mut live.microphone,
                    cx,
                )
            });
            (self.level, self.peak) = (0.0, 0.0);
        }
    }

    pub(super) fn hear(&mut self, level: f32) {
        self.level = level.max(self.level * FALL);
        self.peak = level.max(self.peak * PEAK_FALLS);
    }

    pub(super) fn read(&mut self, cx: &mut Context<Recording>) {
        let camera = self.camera.as_ref().and_then(|it| it.device.as_ref());
        let shot = camera.and_then(|camera| camera.picture(CAMERA_HEIGHT));
        if let Some(new) = shot.map(pixels).and_then(picture) {
            swap(&mut self.seen, Some(new), cx);
        }
        let microphone = self.microphone.as_ref().and_then(|it| it.device.as_ref());
        if let Some(level) = microphone.map(|microphone| microphone.level()) {
            self.hear(level);
        }
    }
}

/// Opens a device on a worker, as that can take a second.
fn opening<T: ?Sized + Send + 'static>(
    id: String,
    open: impl FnOnce(&str) -> Result<Box<T>, CaptureProblem> + Send + 'static,
    place: fn(&mut Live) -> &mut Option<Opened<T>>,
    cx: &mut Context<Recording>,
) -> Opened<T> {
    let wanted = id.clone();
    let device = cx.background_spawn(async move { open(&wanted) });
    let task = cx.spawn(async move |this, cx| {
        let device = device.await;
        this.update(cx, |this, cx| {
            match device {
                Ok(device) => {
                    if let Some(opened) = place(&mut this.live) {
                        opened.device = Some(device);
                    }
                }
                Err(problem) => this.problem = Some(problem.to_string().into()),
            }
            cx.notify();
        })
        .ok();
    });
    Opened {
        id,
        device: None,
        _opening: task,
    }
}

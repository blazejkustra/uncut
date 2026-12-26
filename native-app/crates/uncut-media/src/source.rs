//! Pictures out of a file, ahead of whoever shows them.

use std::sync::Arc;
use std::time::Duration;

use crate::{Colour, Frame, MediaError, MediaFile, MediaTime, Rate, Rotation};

/// One lane: a decoder that runs ahead of its reader on a thread of its own.
pub trait FrameSource: Send + Sync {
    fn info(&self) -> &SourceInfo;
    /// Returns at once. The newest seek wins, and frames of older ones are dropped.
    fn seek(&self, at: MediaTime);
    /// Never blocks. The frame at `at` is the last that starts at or before `at` + 0.0001 s; the
    /// source adds that tolerance. Before the first frame it is the first, after the last the
    /// last. Taking a frame lets the lane drop those before it.
    fn take(&self, at: MediaTime) -> Taken;
    /// `None` is the source's size. Applied at the next sync sample, and at once by a seek.
    fn prefer_size(&self, size: Option<(u32, u32)>);
    /// Frames kept ready, with the one shown: 6 on screen, 2 for a coming clip.
    fn set_ahead(&self, frames: usize);
    /// Closes the decoder and frees its memory. The next seek opens it again.
    fn park(&self);
    fn state(&self) -> LaneState;
    /// Blocks until `take(at)` is exact, the lane fails or the time is up. For exports and stills.
    fn wait(&self, at: MediaTime, limit: Duration) -> Result<Arc<Frame>, MediaError>;
}

pub enum Taken {
    Exact(Arc<Frame>),
    /// The one asked for isn't there yet. This one was before it.
    Earlier(Arc<Frame>),
    Nothing,
}

#[derive(Clone, Debug)]
pub struct LaneState {
    pub ready: usize,
    /// The estimate of what the decoder holds outside our own frames.
    pub reference_bytes: u64,
    /// The decoder is closed.
    pub parked: bool,
    pub error: Option<MediaError>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SourceInfo {
    /// Before rotation.
    pub size: (u32, u32),
    pub rotation: Rotation,
    pub colour: Colour,
    /// As in `Frame`.
    pub mastering_peak: Option<f32>,
    pub rate: Rate,
    /// When the first picture appears and the last one ends.
    pub first: MediaTime,
    pub end: MediaTime,
    /// Counted in an MP4 or MOV, else estimated from the length and the rate.
    pub frames: u64,
}

pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct LaneOptions {
    pub first: MediaTime,
    pub ahead: usize,
    pub size: Option<(u32, u32)>,
    /// Called when a frame that `take` missed is there, and when the lane fails.
    pub wake: Option<Wake>,
}

/// VideoToolbox on the Mac, ffmpeg pipes everywhere. Asked in order; `Unsupported` moves on to the
/// next.
pub trait Decoders: Send + Sync {
    /// Opens the lane and seeks to `first`. Reads no pixels before it returns.
    fn open(
        &self,
        file: &Arc<MediaFile>,
        options: LaneOptions,
    ) -> Result<Box<dyn FrameSource>, MediaError>;
    /// One exact picture for posters and strips. Blocks. The size is an upper bound.
    fn picture(
        &self,
        file: &Arc<MediaFile>,
        at: MediaTime,
        size: Option<(u32, u32)>,
    ) -> Result<Arc<Frame>, MediaError>;
}

/// What a lane decodes with: one picture after the other, on one thread.
pub trait FrameReader: Send {
    /// Makes the picture shown at `at` the next one. After the end that is the last picture or
    /// none, before the beginning the first. Reads on instead of starting again when that is
    /// cheaper. A size that changed holds from here.
    fn start_at(&mut self, at: MediaTime) -> Result<(), MediaError>;
    /// The next picture that can be decoded, in the order they are shown. Blocks, but returns soon
    /// after `stop` says so, and can go on afterwards.
    fn next(&mut self, stop: &dyn Fn() -> bool) -> Result<Read, MediaError>;
    /// Holds from the next sync sample or `start_at` on.
    fn set_size(&mut self, size: Option<(u32, u32)>);
}

pub enum Read {
    Frame(Frame),
    End,
    Stopped,
}

/// The largest even size inside `bound` with the shape of `size`, never above it. `None` when
/// that is the whole picture.
pub fn fitted(size: (u32, u32), bound: Option<(u32, u32)>) -> Option<(u32, u32)> {
    let bound = bound?;
    let share = |bound: u32, side: u32| f64::from(bound.max(2)) / f64::from(side.max(1));
    let share = share(bound.0, size.0).min(share(bound.1, size.1));
    if share >= 1.0 {
        return None;
    }
    let side = |side: u32| ((f64::from(side) * share / 2.0).round() as u32 * 2).max(2);
    Some((side(size.0), side(size.1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bound_keeps_the_shape_and_never_enlarges() {
        assert_eq!(fitted((3840, 2160), Some((480, 480))), Some((480, 270)));
        assert_eq!(fitted((1080, 1920), Some((480, 480))), Some((270, 480)));
        assert_eq!(fitted((640, 360), Some((640, 360))), None);
        assert_eq!(fitted((640, 360), Some((9000, 9000))), None);
        assert_eq!(fitted((640, 360), None), None);
        assert_eq!(fitted((4000, 2), Some((100, 100))), Some((100, 2)));
    }
}

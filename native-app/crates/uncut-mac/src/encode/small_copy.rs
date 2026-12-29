//! The pictures of the small copy of a video: decoded, toned down and made smaller like those of an
//! export, all of it on the GPU and the video chips.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;

use objc2::rc::autoreleasepool;
use smallvec::smallvec;
use uncut_core::moves::Motion;
use uncut_core::transition::TransitionEffect;
use uncut_media::tools::Tools;
use uncut_media::{
    Codec, Frame, FrameReader, FrameSink, MediaAddress, MediaError, MediaFile, MediaTime,
    PixelLayout, Read, Rotation, SMALL_COPY_BITS, small_copy_scale, small_copy_size,
};
use uncut_render::{
    Compositor, Content, FramePlan, FrameSet, Gpu, Layer, LayerId, OutputPool, Planes, RenderError,
    Slot,
};
use wgpu::SubmissionIndex;

use super::compressor::{Amount, Recipe};
use super::sink::{MacSink, Written, time};
use crate::decode::video_reader;
use crate::import::native_importer;
use crate::output::surface_pool;

/// Any picture is near one that can be decoded on its own.
const KEY_FRAME_EVERY: u8 = 10;
/// Pictures the GPU works on while the next one is decoded.
const IN_FLIGHT: usize = 2;
const FOOTAGE: &str = "footage";

/// How much of the pictures an encoder keeps.
#[derive(Clone, Copy, Debug)]
pub struct SmallCopyQuality {
    pub codec: Codec,
    /// From 0 to 1.
    pub share: f32,
    /// In a second at 1280x720 and 30 pictures. Where they need more, less of them is kept.
    pub most_bits: Option<f64>,
}

/// How much more an encoder writes for a little more quality: `e` to the power of so many times the
/// step, measured on H.264 and HEVC between 0.5 and 0.9.
const BITS_FOR_QUALITY: f64 = 8.0;
const LEAST_SHARE: f32 = 0.0;

/// Keeps an encoder within its bits: VideoToolbox can hold either a quality or a rate. Every group of
/// pictures has one quality, and says when it is written which one the bits would have been right
/// for. A busy encoder writes a group long after it got it.
struct Pace {
    best: f32,
    share: f32,
    /// In a second.
    most_bits: Option<f64>,
    given: usize,
    /// Of the groups that aren't written yet, the oldest first.
    shares: VecDeque<f32>,
    group: Vec<Written>,
}

impl Pace {
    /// `scale` is how many times the bits this video may take.
    fn new(quality: &SmallCopyQuality, scale: f64) -> Self {
        Self {
            best: quality.share,
            share: quality.share,
            most_bits: quality.most_bits.map(|bits| bits * scale),
            given: 0,
            shares: VecDeque::new(),
            group: Vec::new(),
        }
    }

    /// The first group is over, whose quality nobody measured. Noise takes 40 times its bits there,
    /// so a second one like it isn't worth the time that waiting saves.
    fn has_only_guessed(&self) -> bool {
        self.given == usize::from(KEY_FRAME_EVERY)
    }

    /// The quality of the picture that comes next, when it is the first of a group.
    fn next(&mut self) -> Option<f32> {
        let is_first = self.given.is_multiple_of(KEY_FRAME_EVERY.into());
        self.given += 1;
        is_first.then(|| {
            self.shares.push_back(self.share);
            self.share
        })
    }

    fn take(&mut self, picture: Written) {
        self.group.push(picture);
        if self.group.len() < usize::from(KEY_FRAME_EVERY) {
            return;
        }
        let bytes: usize = self.group.iter().map(|it| it.bytes).sum();
        let seconds: f64 = self.group.iter().map(|it| it.seconds).sum();
        self.group.clear();
        let (Some(share), Some(most)) = (self.shares.pop_front(), self.most_bits) else {
            return;
        };
        if seconds > 0.0 {
            let bits = bytes as f64 * 8.0 / seconds;
            let too_much = (bits.max(1.0) / most).ln() / BITS_FOR_QUALITY;
            self.share = (share - too_much as f32).clamp(LEAST_SHARE, self.best);
        }
    }
}

pub const SMALL_COPY_QUALITY: SmallCopyQuality = SmallCopyQuality {
    codec: Codec::Hevc,
    share: 0.83,
    most_bits: Some(SMALL_COPY_BITS),
};

/// Draws the pictures of a video into a new file, without its sound, and tells the seconds that are
/// done. `Unsupported` when the video chips don't take the video. Blocks.
pub fn draw_small_copy(
    tools: &Tools,
    path: &Path,
    to: &Path,
    quality: &SmallCopyQuality,
    on_seconds: &mut dyn FnMut(f64),
) -> Result<(), MediaError> {
    let file = MediaFile::open(&MediaAddress::File(path.to_path_buf()), tools)?;
    let mut reader = video_reader(&file)?;
    reader.start_at(MediaTime::ZERO)?;
    let mut drawer = Drawer::new(&file, to, quality)?;
    while let Read::Frame(picture) = autoreleasepool(|_| reader.next(&|| false))? {
        let end = picture.end;
        autoreleasepool(|_| drawer.add(Arc::new(picture)))?;
        on_seconds(end.seconds());
    }
    drawer.finish()
}

struct Drawer {
    gpu: Arc<Gpu>,
    compositor: Compositor,
    output: Box<dyn OutputPool>,
    plan: FramePlan,
    drawing: VecDeque<Drawing>,
    sink: MacSink,
    pace: Pace,
}

struct Drawing {
    from: MediaTime,
    to: MediaTime,
    planes: Planes,
    drawn: SubmissionIndex,
}

impl Drawer {
    fn new(file: &MediaFile, to: &Path, quality: &SmallCopyQuality) -> Result<Self, MediaError> {
        let (Some(info), Some(index)) = (file.info(), file.index()) else {
            return Err(MediaError::Unsupported("it has no index".into()));
        };
        let size = small_copy_size(upright(info.size, info.rotation));
        let recipe = Recipe {
            codec: quality.codec,
            key_frame_every: KEY_FRAME_EVERY.into(),
            is_fast: false,
            amount: Amount::Quality(quality.share),
        };
        let gpu = Gpu::new().map_err(not_drawn)?;
        let importer = native_importer(&gpu).map_err(not_drawn)?;
        Ok(Self {
            compositor: Compositor::new(Arc::clone(&gpu), importer).map_err(not_drawn)?,
            output: surface_pool(&gpu, size, PixelLayout::Nv12).map_err(not_drawn)?,
            plan: plan_of(size),
            drawing: VecDeque::new(),
            sink: MacSink::timed(to.to_path_buf(), size, index.timescale(), &recipe)?,
            pace: Pace::new(quality, small_copy_scale(info)),
            gpu,
        })
    }

    fn add(&mut self, picture: Arc<Frame>) -> Result<(), MediaError> {
        while self.drawing.len() >= IN_FLIGHT {
            self.hand_over()?;
        }
        let (from, to) = (picture.start, picture.end);
        let planes = self.output.acquire(&self.gpu).map_err(not_drawn)?;
        let frames = FrameSet(smallvec![(footage(), picture)]);
        let drawn = self
            .compositor
            .compose_planes(&self.plan, &frames, &planes)
            .map_err(not_drawn)?;
        self.drawing.push_back(Drawing {
            from,
            to,
            planes,
            drawn,
        });
        Ok(())
    }

    /// Gives the oldest picture to the encoder once the GPU is done with it.
    fn hand_over(&mut self) -> Result<(), MediaError> {
        let Some(oldest) = self.drawing.pop_front() else {
            return Ok(());
        };
        let finished = self.output.finish(&self.gpu, oldest.planes, oldest.drawn);
        let shows = (time(oldest.from), time(oldest.to));
        if self.pace.has_only_guessed() {
            self.sink.wait_for_pictures()?;
        }
        for picture in self.sink.take_written() {
            self.pace.take(picture);
        }
        if let Some(share) = self.pace.next() {
            self.sink.set_amount(Amount::Quality(share))?;
        }
        self.sink.add(&finished.map_err(not_drawn)?, shows)
    }

    fn finish(mut self) -> Result<(), MediaError> {
        while !self.drawing.is_empty() {
            self.hand_over()?;
        }
        Box::new(self.sink).finish()
    }
}

fn upright((width, height): (u32, u32), rotation: Rotation) -> (u32, u32) {
    match rotation {
        Rotation::None | Rotation::Half => (width, height),
        Rotation::Clockwise90 | Rotation::Clockwise270 => (height, width),
    }
}

fn footage() -> LayerId {
    LayerId {
        item: FOOTAGE.into(),
        slot: Slot::Picture,
    }
}

/// The footage alone, on the whole picture.
fn plan_of(size: (u32, u32)) -> FramePlan {
    FramePlan {
        canvas: size,
        background: [0.0, 0.0, 0.0, 1.0],
        layers: vec![Layer {
            item: FOOTAGE.into(),
            content: Content::Footage,
            clip_box: None,
            resting_area: None,
            opacity: 1.0,
            motion: Motion::default(),
            cut: TransitionEffect::default(),
            effects: None,
            faces: Vec::new(),
            matte: None,
            shaders: Vec::new(),
            local: 0.0,
            seconds: 0.0,
        }],
    }
}

fn not_drawn(error: RenderError) -> MediaError {
    MediaError::Encoder(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes as an encoder does that needs four times the bits at the best quality, and gives
    /// each group back so many groups later.
    fn shares(late: usize) -> Vec<f32> {
        let mut pace = Pace::new(&SMALL_COPY_QUALITY, 1.0);
        let mut shares = Vec::new();
        for group in 0..12_usize {
            let next = (0..KEY_FRAME_EVERY).filter_map(|_| pace.next()).last();
            shares.push(next.expect("a group begins"));
            let Some(share) = group.checked_sub(late).map(|written| shares[written]) else {
                continue;
            };
            let more = f64::from(share - SMALL_COPY_QUALITY.share) * BITS_FOR_QUALITY;
            let bits = SMALL_COPY_BITS * 4.0 * more.exp();
            for _ in 0..KEY_FRAME_EVERY {
                pace.take(Written {
                    bytes: (bits / 30.0 / 8.0) as usize,
                    seconds: 1.0 / 30.0,
                });
            }
        }
        shares
    }

    #[test]
    fn a_late_encoder_gets_no_lower_quality_than_a_quick_one() {
        for late in 0..4 {
            let shares = shares(late);
            let (first, rest) = shares.split_at(late + 1);
            assert!(first.iter().all(|share| *share == SMALL_COPY_QUALITY.share));
            assert!(
                rest.iter().all(|share| (share - 0.657).abs() < 0.001),
                "{shares:?}"
            );
        }
    }
}

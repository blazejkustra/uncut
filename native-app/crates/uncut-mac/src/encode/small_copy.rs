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
const KEY_FRAME_EVERY: i32 = 10;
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

/// Keeps an encoder within its bits: VideoToolbox can hold either a quality or a rate.
struct Pace {
    best: f32,
    share: f32,
    /// In a second.
    most_bits: Option<f64>,
    seen: Written,
}

impl Pace {
    /// `scale` is how many times the bits this video may take.
    fn new(quality: &SmallCopyQuality, scale: f64) -> Self {
        Self {
            best: quality.share,
            share: quality.share,
            most_bits: quality.most_bits.map(|bits| bits * scale),
            seen: Written::default(),
        }
    }

    /// The quality for what comes next, when it is another one.
    fn follow(&mut self, written: Written) -> Option<f32> {
        let most = self.most_bits?;
        let seconds = written.seconds - self.seen.seconds;
        let has_whole_group =
            written.pictures - self.seen.pictures >= u64::from(KEY_FRAME_EVERY.unsigned_abs());
        if !has_whole_group || seconds <= 0.0 {
            return None;
        }
        let bits = (written.bytes - self.seen.bytes) as f64 * 8.0 / seconds;
        self.seen = written;
        let too_much = (bits.max(1.0) / most).ln() / BITS_FOR_QUALITY;
        let share = (self.share - too_much as f32).clamp(LEAST_SHARE, self.best);
        let has_changed = share != self.share;
        self.share = share;
        has_changed.then_some(share)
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
            key_frame_every: KEY_FRAME_EVERY,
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
        if let Some(share) = self.pace.follow(self.sink.written()) {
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

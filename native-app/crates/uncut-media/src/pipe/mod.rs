//! Pictures through ffmpeg: raw planes over a pipe. The decoder of the Linux server, and
//! everywhere for files the platform's decoder or our index can't take.

mod encoders;
mod reader;
mod showinfo;
mod sink;
mod subtitles;

use std::sync::Arc;

pub use self::encoders::pipe_encoders;
pub(crate) use self::encoders::with_libx264;
use self::reader::PipeReader;
pub use self::subtitles::{SoftSubtitles, add_subtitles};
use crate::pool::LanePool;
use crate::source::fitted;
use crate::tools::Tools;
use crate::{
    Decoders, Frame, FrameReader, FrameSource, Lane, LaneOptions, MediaError, MediaFile, MediaTime,
    Read,
};

/// Seconds before the end in which its last picture is looked for.
const LAST_PICTURE_WITHIN: [f64; 3] = [1.0, 10.0, 100.0];

pub fn pipe_decoders(tools: &Tools) -> Arc<dyn Decoders> {
    Arc::new(PipeDecoders {
        tools: tools.clone(),
        pool: LanePool::shared(),
    })
}

struct PipeDecoders {
    tools: Tools,
    pool: Arc<LanePool>,
}

impl PipeDecoders {
    fn reader(&self, file: &Arc<MediaFile>) -> Result<PipeReader, MediaError> {
        self.tools.ffmpeg()?;
        PipeReader::new(self.tools.clone(), Arc::clone(file))
    }
}

impl Decoders for PipeDecoders {
    fn open(
        &self,
        file: &Arc<MediaFile>,
        options: LaneOptions,
    ) -> Result<Box<dyn FrameSource>, MediaError> {
        let reader = self.reader(file)?;
        let info = reader.info().clone();
        let frame_bytes = reader.frame_bytes();
        let (tools, file) = (self.tools.clone(), Arc::clone(file));
        let reference_bytes = file.reference_bytes();
        let open = move || {
            let reader = PipeReader::new(tools.clone(), Arc::clone(&file))?;
            Ok(Box::new(reader) as Box<dyn FrameReader>)
        };
        let lane = Lane::new(
            info,
            frame_bytes,
            reference_bytes,
            options,
            &self.pool,
            Box::new(open),
        )?;
        Ok(Box::new(lane))
    }

    fn picture(
        &self,
        file: &Arc<MediaFile>,
        at: MediaTime,
        size: Option<(u32, u32)>,
    ) -> Result<Arc<Frame>, MediaError> {
        let mut reader = self.reader(file)?;
        let size = fitted(reader.info().size, size);
        one_picture(&mut reader, at, size)
    }
}

/// The picture at a time, from a reader made for it. After the end that is the last one.
pub fn one_picture(
    reader: &mut dyn FrameReader,
    at: MediaTime,
    size: Option<(u32, u32)>,
) -> Result<Arc<Frame>, MediaError> {
    reader.set_size(size);
    reader.start_at(at.plus(MediaTime::TOLERANCE))?;
    if let Read::Frame(frame) = reader.next(&|| false)? {
        return Ok(Arc::new(frame));
    }
    let retreats = LAST_PICTURE_WITHIN.map(|seconds| at.minus(MediaTime::from_seconds(seconds)));
    for from in retreats {
        reader.start_at(from)?;
        let mut last = None;
        while let Read::Frame(frame) = reader.next(&|| false)? {
            last = Some(Arc::new(frame));
        }
        if let Some(frame) = last {
            return Ok(frame);
        }
    }
    Err(MediaError::unreadable("there is no picture there"))
}

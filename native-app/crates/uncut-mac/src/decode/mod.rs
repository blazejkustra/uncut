//! Pictures through VideoToolbox, and stills through ImageIO.

mod picture;
mod reader;
mod session;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use uncut_media::{
    Decoders, Frame, FrameReader, FrameSource, Lane, LaneOptions, LanePool, MediaError, MediaFile,
    MediaKind, MediaTime, OpenReader, PixelLayout, SourceInfo, fitted, one_picture,
};

pub use self::picture::NativePicture;
pub(crate) use self::picture::copy_grey;
use self::reader::VideoReader;
use self::session::{Format, Session};
use crate::still::StillReader;

/// The decoders of this Mac. What they can't take is `Unsupported`.
pub fn mac_decoders() -> Arc<dyn Decoders> {
    Arc::new(MacDecoders {
        pool: LanePool::shared(),
        known: Mutex::default(),
    })
}

struct MacDecoders {
    pool: Arc<LanePool>,
    /// Whether VideoToolbox takes a sample entry. Asking costs a few milliseconds.
    known: Mutex<HashMap<Vec<u8>, bool>>,
}

impl MacDecoders {
    fn check(&self, file: &MediaFile) -> Result<(), MediaError> {
        if file.probe().kind == MediaKind::Image {
            return StillReader::check(file);
        }
        let index = file.index().ok_or_else(|| unsupported("it has no index"))?;
        let entry = &index.entry;
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let is_taken = *known.entry(entry.bytes.clone()).or_insert_with(|| {
            Format::new(entry)
                .and_then(|format| Session::new(&format, None).map(|_| ()))
                .is_ok()
        });
        if is_taken {
            Ok(())
        } else {
            Err(unsupported("this Mac has no decoder for it"))
        }
    }
}

fn unsupported(text: &str) -> MediaError {
    MediaError::Unsupported(text.into())
}

pub(crate) fn info_of(file: &MediaFile) -> Result<&SourceInfo, MediaError> {
    file.info().ok_or_else(|| unsupported("it has no pictures"))
}

fn reader(file: &Arc<MediaFile>) -> Result<Box<dyn FrameReader>, MediaError> {
    if file.probe().kind == MediaKind::Image {
        Ok(Box::new(StillReader::new(file)?))
    } else {
        Ok(Box::new(VideoReader::new(file)?))
    }
}

/// Every picture of an indexed video, one after the other.
pub(crate) fn video_reader(file: &Arc<MediaFile>) -> Result<impl FrameReader, MediaError> {
    VideoReader::new(file)
}

fn frame_bytes(file: &MediaFile, info: &SourceInfo) -> u64 {
    let layout = file
        .index()
        .map_or(PixelLayout::Rgba8, |index| session::layout_of(&index.entry));
    layout.frame_bytes(info.size)
}

impl Decoders for MacDecoders {
    fn open(
        &self,
        file: &Arc<MediaFile>,
        options: LaneOptions,
    ) -> Result<Box<dyn FrameSource>, MediaError> {
        self.check(file)?;
        let info = info_of(file)?.clone();
        let frame_bytes = frame_bytes(file, &info);
        let reference_bytes = file.reference_bytes();
        let file = Arc::clone(file);
        let open: OpenReader = Box::new(move || reader(&file));
        let lane = Lane::new(
            info,
            frame_bytes,
            reference_bytes,
            options,
            &self.pool,
            open,
        )?;
        Ok(Box::new(lane))
    }

    fn picture(
        &self,
        file: &Arc<MediaFile>,
        at: MediaTime,
        size: Option<(u32, u32)>,
    ) -> Result<Arc<Frame>, MediaError> {
        self.check(file)?;
        let size = fitted(info_of(file)?.size, size);
        one_picture(&mut *reader(file)?, at, size)
    }
}

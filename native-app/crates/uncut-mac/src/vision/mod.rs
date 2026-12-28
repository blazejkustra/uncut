//! What Apple's Vision sees in footage: people, whatever stands out, faces, and an object that is
//! followed. It runs in a process of its own, as a fault inside Vision ends the whole program.

mod faces;
mod lead;
mod matte;
mod people;
mod track;

use std::path::Path;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, Message};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_video::CVPixelBuffer;
use objc2_foundation::{NSArray, NSDictionary, NSError};
use objc2_image_io::CGImagePropertyOrientation;
use objc2_vision::{VNImageRequestHandler, VNRequest, VNSequenceRequestHandler};
use uncut_core::clip_box::Rect;
use uncut_media::tools::Tools;
use uncut_media::{
    Frame, FrameReader, MediaAddress, MediaError, MediaFile, MediaTime, Read, Rotation,
};

use crate::decode::{NativePicture, video_reader};

pub use faces::find_faces;
pub use lead::{find_leads, find_people};
pub use matte::make_mattes;
pub use people::are_people_in;
pub use track::follow_object;

/// Calls `see` with each frame of a video that shows between two seconds, until it says to stop.
fn each_frame(
    tools: &Tools,
    path: &Path,
    (from, to): (f64, f64),
    see: &mut dyn FnMut(&Seen) -> Result<bool, MediaError>,
) -> Result<(), MediaError> {
    let file = MediaFile::open(&MediaAddress::File(path.to_path_buf()), tools)?;
    let mut reader = video_reader(&file)?;
    reader.start_at(MediaTime::from_seconds(from))?;
    loop {
        let goes_on = autoreleasepool(|_| {
            let Read::Frame(frame) = reader.next(&|| false)? else {
                return Ok(false);
            };
            if frame.start.seconds() >= to {
                return Ok(false);
            }
            see(&Seen { frame })
        });
        if !goes_on? {
            return Ok(());
        }
    }
}

/// A frame for Vision to look at.
struct Seen {
    frame: Frame,
}

impl Seen {
    fn seconds(&self) -> f64 {
        self.frame.start.seconds()
    }

    fn until(&self) -> f64 {
        self.frame.end.seconds()
    }

    fn picture(&self) -> Result<&NativePicture, MediaError> {
        let picture = NativePicture::of(&self.frame);
        picture.ok_or_else(|| MediaError::Unsupported("its pictures aren't the Mac's own".into()))
    }

    fn pixels(&self) -> Result<&CVPixelBuffer, MediaError> {
        Ok(self.picture()?.buffer())
    }

    fn orientation(&self) -> CGImagePropertyOrientation {
        match self.frame.rotation {
            Rotation::None => CGImagePropertyOrientation::Up,
            Rotation::Clockwise90 => CGImagePropertyOrientation::Right,
            Rotation::Half => CGImagePropertyOrientation::Down,
            Rotation::Clockwise270 => CGImagePropertyOrientation::Left,
        }
    }

    fn upright(&self) -> (u32, u32) {
        let (width, height) = self.frame.size;
        if self.frame.rotation.swaps_sides() {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Asks about this frame alone. The handler has to be kept for some answers.
    fn ask(&self, requests: &[&VNRequest]) -> Result<Retained<VNImageRequestHandler>, MediaError> {
        let options = NSDictionary::<_, AnyObject>::new();
        // SAFETY: no options are given, so none can be of a wrong type, and nobody writes to the
        // pixels of a decoded picture.
        let handler = unsafe {
            VNImageRequestHandler::initWithCVPixelBuffer_orientation_options(
                VNImageRequestHandler::alloc(),
                self.pixels()?,
                self.orientation(),
                &options,
            )
        };
        let asked = handler.performRequests_error(&NSArray::from_slice(requests));
        asked.map_err(|error| failed(&error))?;
        Ok(handler)
    }

    /// Asks about this frame as the next one of a sequence.
    fn ask_next(
        &self,
        sequence: &VNSequenceRequestHandler,
        requests: &[&VNRequest],
    ) -> Result<(), MediaError> {
        // SAFETY: nobody writes to the pixels of a decoded picture.
        let asked = unsafe {
            sequence.performRequests_onCVPixelBuffer_orientation_error(
                &NSArray::from_slice(requests),
                self.pixels()?,
                self.orientation(),
            )
        };
        asked.map_err(|error| failed(&error))
    }
}

fn failed(error: &NSError) -> MediaError {
    MediaError::Decoder(format!("Vision stopped: {}", error.localizedDescription()))
}

fn sequence() -> Retained<VNSequenceRequestHandler> {
    // SAFETY: a plain object without arguments.
    unsafe { VNSequenceRequestHandler::new() }
}

/// Vision counts from the bottom left.
fn from_vision(area: CGRect) -> Option<Rect> {
    let (left, top) = (area.origin.x, 1.0 - area.origin.y - area.size.height);
    let (x, y) = (left.max(0.0), top.max(0.0));
    let w = (left + area.size.width).min(1.0) - x;
    let h = (top + area.size.height).min(1.0) - y;
    (w > 0.0 && h > 0.0).then_some(Rect { x, y, w, h })
}

fn to_vision(area: Rect) -> CGRect {
    CGRect {
        origin: CGPoint {
            x: area.x,
            y: 1.0 - area.y - area.h,
        },
        size: CGSize {
            width: area.w,
            height: area.h,
        },
    }
}

fn all_of<T: Message>(answers: Option<Retained<NSArray<T>>>) -> Vec<Retained<T>> {
    answers.map(|answers| answers.to_vec()).unwrap_or_default()
}

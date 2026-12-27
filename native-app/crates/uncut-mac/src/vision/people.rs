use std::path::Path;

use objc2::rc::autoreleasepool;
use uncut_core::vision::Need;
use uncut_media::tools::Tools;
use uncut_media::{FrameReader, MediaAddress, MediaError, MediaFile, MediaTime, Read};

use super::Seen;
use super::matte::Looker;
use crate::decode::{copy_grey, video_reader};

/// The share of a picture that somebody in it covers at least.
const LEAST: f64 = 0.002;

/// Whether the mattes of people would keep anything at one of these seconds. It ends with the first
/// that would.
pub fn are_people_in(
    tools: &Tools,
    path: &Path,
    seconds: &[f64],
    tell: &mut dyn FnMut(f64),
) -> Result<bool, MediaError> {
    let file = MediaFile::open(&MediaAddress::File(path.to_path_buf()), tools)?;
    let mut reader = video_reader(&file)?;
    for at in seconds {
        reader.start_at(MediaTime::from_seconds(*at))?;
        let is_there = autoreleasepool(|_| {
            let Read::Frame(frame) = reader.next(&|| false)? else {
                return Ok(false);
            };
            covers_enough(&Seen { frame })
        });
        if is_there? {
            return Ok(true);
        }
        tell(*at);
    }
    Ok(false)
}

fn covers_enough(seen: &Seen) -> Result<bool, MediaError> {
    let Some(mask) = Looker::new(Need::Person).look_at(seen)? else {
        return Ok(false);
    };
    let (_, alpha) = copy_grey(&mask)?;
    let kept = alpha.iter().filter(|level| **level > 127).count();
    Ok(kept as f64 >= alpha.len() as f64 * LEAST)
}

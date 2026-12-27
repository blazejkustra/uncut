//! How large a video becomes. At a constant quality that depends on what is in it, so a few short
//! pieces of it are made.

use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::sync::Arc;
use std::{io, iter};

use uncut_media::{Cancel, Codec, Encoder};

use super::ExportSettings;
use super::edit::Edit;
use super::place::WorkFolder;
use super::write::{Job, Writer};
use crate::{EngineError, MediaLibrary, Platform};

/// A film of this many seconds or less is told by the fewest pieces, a longer one by up to twice as
/// many.
const SHORT_FILM: f64 = 48.0;
/// Where the film is asked whether anything is heard.
const MOMENTS: u32 = 32;
/// 48 kHz stereo in 24 bits, as ProRes films have it.
const PLAIN_SOUND: u32 = 48_000 * 2 * 24;

/// How many pictures a piece has, and how many pieces a short film gets.
#[derive(Clone, Copy)]
struct Pieces {
    length: u64,
    fewest: u64,
}

/// The Mac's encoder starts a new group with every twelfth picture, so these are whole groups.
const USUAL: Pieces = Pieces {
    length: 24,
    fewest: 16,
};
/// x264 looks 40 pictures ahead and spends less near the end of a video. In a piece of this length
/// that makes up for the whole picture at its start, which a long video has far less often.
const OF_X264: Pieces = Pieces {
    length: 48,
    fewest: 8,
};

/// About how many bytes an export writes. Makes its files in a folder beside `settings.output` that
/// is gone at the end.
pub fn measure_size(
    platform: &Platform,
    library: Arc<dyn MediaLibrary>,
    settings: &ExportSettings,
    cancel: &Cancel,
) -> Result<u64, EngineError> {
    let edit = Edit::new(settings, library.as_ref(), &mut Vec::new())?;
    let folder = WorkFolder::beside(&settings.output)?;
    let job = Job::new(platform, library, settings, edit, cancel);
    let encoder = job.encoder()?;
    let pieces = match (settings.codec, encoder) {
        (Codec::H264, Encoder::Software) => OF_X264,
        _ => USUAL,
    };
    let pieces = pieces.of(job.times.pictures, job.times.rate.per_second());
    let bytes = write_pieces(&job, &folder, encoder, &pieces)? as f64;
    let made: u64 = pieces.iter().map(|piece| piece.end - piece.start).sum();
    let pictures = bytes / made as f64 * job.times.pictures as f64;
    let seconds = job.times.pictures as f64 / job.times.rate.per_second();
    Ok((pictures + seconds * sound_bits(&job) / 8.0) as u64)
}

/// Bits a second. Silence takes next to none, but for ProRes, whose sound isn't made smaller.
fn sound_bits(job: &Job) -> f64 {
    let settings = job.settings;
    if !settings.sound {
        return 0.0;
    }
    if settings.codec.is_prores() {
        return f64::from(PLAIN_SOUND);
    }
    let encode = job.encode_settings("".into(), settings.encoder);
    f64::from(encode.sound_bitrate()) * share_with_sound(&job.edit)
}

fn share_with_sound(edit: &Edit) -> f64 {
    let ducking = HashMap::new();
    let moments =
        (0..MOMENTS).map(|moment| (f64::from(moment) + 0.5) / f64::from(MOMENTS) * edit.frames);
    let is_heard = |frame: &f64| {
        let audible = edit.heard.audible_at(frame.floor(), &ducking);
        audible.iter().any(|sound| !sound.muted)
    };
    moments.filter(is_heard).count() as f64 / f64::from(MOMENTS)
}

impl Pieces {
    /// The middles of equally long parts of the video, or all of a short one.
    fn of(self, pictures: u64, rate: f64) -> Vec<Range<u64>> {
        let Self { length, fewest } = self;
        let seconds = pictures as f64 / rate;
        let count = (seconds / SHORT_FILM * fewest as f64) as u64;
        let count = count.clamp(fewest, 2 * fewest);
        if pictures <= count * length {
            return iter::once(0..pictures).collect();
        }
        let starts = (0..count).map(|piece| {
            let middle = (2 * piece + 1) * pictures / (2 * count);
            middle.saturating_sub(length / 2)
        });
        starts.map(|start| start..start + length).collect()
    }
}

/// Each into a file of its own, so that none leans on the one before. Returns their bytes.
fn write_pieces(
    job: &Job,
    folder: &WorkFolder,
    encoder: Encoder,
    pieces: &[Range<u64>],
) -> Result<u64, EngineError> {
    let file = |number: usize| folder.file(&format!("{number}.{}", job.settings.codec.extension()));
    let open = |number| {
        let mut settings = job.encode_settings(file(number), encoder);
        settings.sound = false;
        job.open(&settings)
    };
    let mut writer = Writer::new(job, open(0)?)?;
    for (number, piece) in pieces.iter().enumerate() {
        if number > 0 {
            writer.change_file(open(number)?)?;
        }
        for (index, picture) in (0..).zip(piece.clone()) {
            if job.cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            writer.draw(picture, index)?;
        }
    }
    writer.finish()?;
    let sizes = (0..pieces.len()).map(|number| fs::metadata(file(number)).map(|file| file.len()));
    sizes
        .sum::<io::Result<u64>>()
        .map_err(|error| EngineError::Media {
            media: None,
            error: error.into(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_lie_evenly_in_the_video_and_a_short_one_is_made_whole() {
        let whole = USUAL.of(100, 30.0);
        assert_eq!((whole.len(), whole[0].clone()), (1, 0..100));
        let of_a_minute = OF_X264.of(1800, 30.0);
        assert_eq!(of_a_minute.len(), 10);
        let ends = (of_a_minute[0].clone(), of_a_minute[9].clone());
        assert_eq!(ends, (66..114, 1686..1734));
        assert_eq!(USUAL.of(1_000_000, 30.0).len(), 32);
    }
}

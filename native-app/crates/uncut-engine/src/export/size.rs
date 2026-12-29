//! How large a video becomes. At a constant quality that depends on what is in it, so a few short
//! pieces of it are made.

use std::collections::HashMap;
use std::fs;
use std::iter;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use uncut_media::index::VideoIndex;
use uncut_media::{Cancel, Codec, Encoder, FileBytes, MediaError};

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

const USUAL: Pieces = Pieces {
    length: 24,
    fewest: 16,
};
/// x264 looks 40 pictures ahead and spends less near the end of a video, so its pieces are longer.
const OF_X264: Pieces = Pieces {
    length: 48,
    fewest: 16,
};
/// How far apart x264 puts pictures that stand on their own when nothing is cut.
const GROUP_OF_X264: u32 = 250;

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
    let pictures = job.times.pictures;
    let pieces = match (settings.codec, encoder) {
        (Codec::H264, Encoder::Software) => OF_X264,
        _ => USUAL,
    };
    let pieces = pieces.of(pictures, job.times.rate.per_second());
    let files = write_pieces(&job, &folder, encoder, &pieces)?;
    let bytes = if settings.codec == Codec::H264 {
        let group = match encoder {
            Encoder::Hardware => job.encode_settings("".into(), encoder).group_on_the_mac(),
            Encoder::Software => GROUP_OF_X264,
        };
        let pieces = files.iter().map(|file| sizes_of_pictures(file));
        let pieces = pieces.collect::<Result<Vec<_>, _>>().map_err(unread)?;
        in_groups(&pieces, u64::from(group), pictures)
    } else {
        let made: u64 = pieces.iter().map(|piece| piece.end - piece.start).sum();
        let sizes = files.iter().map(|file| Ok(fs::metadata(file)?.len()));
        let bytes: u64 = sizes.sum::<Result<_, _>>().map_err(unread)?;
        bytes as f64 / made as f64 * pictures as f64
    };
    let seconds = pictures as f64 / job.times.rate.per_second();
    Ok((bytes + seconds * sound_bits(&job) / 8.0) as u64)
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

/// Each into a file of its own, so that none leans on the one before. HEVC aims at a bitrate and
/// needs a while to get there, so all of its pieces go into one.
fn write_pieces(
    job: &Job,
    folder: &WorkFolder,
    encoder: Encoder,
    pieces: &[Range<u64>],
) -> Result<Vec<PathBuf>, EngineError> {
    let extension = job.settings.codec.extension();
    let is_one = job.settings.codec == Codec::Hevc;
    let mut files = vec![folder.file(&format!("0.{extension}"))];
    let open = |file: &Path| {
        let mut settings = job.encode_settings(file.to_path_buf(), encoder);
        settings.sound = false;
        job.open(&settings)
    };
    let mut writer = Writer::new(job, open(&files[0])?)?;
    let mut index = 0;
    for (number, piece) in pieces.iter().enumerate() {
        if number > 0 && !is_one {
            let next = folder.file(&format!("{number}.{extension}"));
            writer.change_file(open(&next)?)?;
            files.push(next);
            index = 0;
        }
        for picture in piece.clone() {
            if job.cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            writer.draw(picture, index)?;
            index += 1;
        }
    }
    writer.finish()?;
    Ok(files)
}

fn sizes_of_pictures(file: &Path) -> Result<Vec<u32>, MediaError> {
    let index = VideoIndex::read(&FileBytes::open(file)?)?;
    Ok(index.samples().iter().map(|sample| sample.size).collect())
}

/// The bytes of a video whose groups start with a picture that stands on its own. A piece may be
/// shorter than a group, and has more of those pictures than its share.
fn in_groups(pieces: &[Vec<u32>], group: u64, pictures: u64) -> f64 {
    let mean = |is_first: bool| {
        let sizes = pieces.iter().flat_map(|sizes| (0..).zip(sizes));
        let sizes = sizes.filter(|(place, _)| (place % group == 0) == is_first);
        let sizes: Vec<_> = sizes.map(|(_, size)| f64::from(*size)).collect();
        sizes.iter().sum::<f64>() / sizes.len().max(1) as f64
    };
    let groups = pictures.div_ceil(group);
    groups as f64 * mean(true) + (pictures - groups) as f64 * mean(false)
}

fn unread(error: MediaError) -> EngineError {
    EngineError::Media { media: None, error }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_lie_evenly_in_the_video_and_a_short_one_is_made_whole() {
        let whole = USUAL.of(100, 30.0);
        assert_eq!((whole.len(), whole[0].clone()), (1, 0..100));
        let of_a_minute = USUAL.of(1800, 30.0);
        assert_eq!(of_a_minute.len(), 20);
        let ends = (of_a_minute[0].clone(), of_a_minute[19].clone());
        assert_eq!(ends, (33..57, 1743..1767));
        assert_eq!(USUAL.of(1_000_000, 30.0).len(), 32);
    }
    #[test]
    fn a_picture_that_stands_on_its_own_counts_once_a_group() {
        let piece = [&[1000_u32][..], &[10; 23][..]].concat();
        let pieces = [piece.clone(), piece];
        assert_eq!(in_groups(&pieces, 250, 500), 2.0 * 1000.0 + 498.0 * 10.0);
    }
}

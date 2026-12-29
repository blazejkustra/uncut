//! The sample table of the video in an MP4 or MOV file: where each frame's bytes are, when it is
//! shown, and from which frame its decode has to start.
//!
//! Fragmented files, tracks that change their codec, several edits, and pictures that are flipped
//! or scaled by the container have no index. ffmpeg plays those.

mod bits;
mod edits;
mod entry;
mod groups;
mod mastering;
mod parameters;
mod tables;

pub use entry::{Entry, VideoCodec};
pub use parameters::ColourTags;
pub use tables::Sample;

use crate::MediaError;
use crate::bytes::ByteSource;
use crate::frame::Rotation;
use crate::isobmff::{Header, be32, boxes, child, damaged, descendant, versioned32};
use crate::time::MediaTime;

const MAX_MOVIE_HEADER: u64 = 128 * 1024 * 1024;
const MAX_TOP_LEVEL_BOXES: usize = 10_000;
/// The shortest `mdhd` and `mvhd` that hold a time scale and a length.
const TIMED_HEADER: usize = 24;

#[derive(Clone, Debug)]
pub struct VideoIndex {
    pub entry: Entry,
    pub rotation: Rotation,
    /// As in `Frame`.
    pub mastering_peak: Option<f32>,
    /// In decode order. `shown` is the time on the media's clock, in `timescale` units.
    samples: Vec<Sample>,
    timescale: u32,
    /// Sample numbers by the time they are shown, and each sample's place in that order.
    order: Vec<u32>,
    ranks: Vec<u32>,
    first_shown: usize,
}

impl VideoIndex {
    pub fn read(source: &dyn ByteSource) -> Result<Self, MediaError> {
        let mut index = Self::from_movie(&movie_header(source)?)?;
        index.mastering_peak = index.read_mastering_peak(source);
        Ok(index)
    }

    fn from_movie(moov: &[u8]) -> Result<Self, MediaError> {
        if child(moov, b"mvex").is_some() {
            return Err(fragmented());
        }
        let movie_scale = child(moov, b"mvhd")
            .filter(|mvhd| mvhd.len() >= TIMED_HEADER)
            .and_then(|mvhd| versioned32(mvhd, 12, 20))
            .unwrap_or(0);
        let (trak, entry) = largest_picture(moov)
            .ok_or_else(|| MediaError::unsupported("no video this index can describe"))?;
        let track_scale = descendant(trak, &[b"mdia", b"mdhd"])
            .filter(|mdhd| mdhd.len() >= TIMED_HEADER)
            .and_then(|mdhd| versioned32(mdhd, 12, 20))
            .filter(|scale| *scale > 0)
            .ok_or_else(|| damaged("no time scale"))?;
        let edit = edits::Shift::read(trak, movie_scale)?;
        let rotation = rotation(trak)?;
        let stbl = descendant(trak, &[b"mdia", b"minf", b"stbl"])
            .ok_or_else(|| damaged("no sample tables"))?;
        let mut samples = tables::read(stbl)?;
        let timescale = edit.apply(&mut samples, track_scale)?;
        Ok(Self::ordered(entry, rotation, samples, timescale))
    }

    fn ordered(entry: Entry, rotation: Rotation, samples: Vec<Sample>, timescale: u32) -> Self {
        let mut order: Vec<u32> = (0..samples.len() as u32).collect();
        order.sort_by_key(|sample| samples[*sample as usize].shown);
        let mut ranks = vec![0; order.len()];
        for (rank, sample) in order.iter().enumerate() {
            ranks[*sample as usize] = rank as u32;
        }
        // What the edit list cuts off starts more than a microsecond before 0 and is never shown.
        let slack = i64::from(timescale / 1_000_000);
        let first = order.partition_point(|sample| samples[*sample as usize].shown < -slack);
        Self {
            mastering_peak: entry.mastering_peak,
            entry,
            rotation,
            samples,
            timescale,
            first_shown: first.min(order.len() - 1),
            order,
            ranks,
        }
    }

    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    /// How many frames there are, with those before 0.
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// The parts of a second that the times are counted in.
    pub fn timescale(&self) -> u32 {
        self.timescale
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The first frame that is ever shown.
    pub fn first_shown(&self) -> usize {
        self.first_shown
    }

    /// The stored sample of the frame shown `rank`-th.
    pub fn sample_of(&self, rank: usize) -> usize {
        self.order[rank] as usize
    }

    pub fn rank_of(&self, sample: usize) -> usize {
        self.ranks[sample] as usize
    }

    pub fn start(&self, rank: usize) -> MediaTime {
        MediaTime::new(self.samples[self.sample_of(rank)].shown, self.timescale)
    }

    /// When the next frame takes over. The last frame ends with its own duration.
    pub fn end(&self, rank: usize) -> MediaTime {
        if rank + 1 < self.len() {
            return self.start(rank + 1);
        }
        let sample = self.samples[self.sample_of(rank)];
        let end = sample.shown.saturating_add(sample.duration.into());
        MediaTime::new(end, self.timescale)
    }

    pub fn duration_of(&self, sample: usize) -> MediaTime {
        MediaTime::new(self.samples[sample].duration.into(), self.timescale)
    }

    /// The frame shown at `at`: the last that starts by then, or the first one before that.
    pub fn frame_at(&self, at: MediaTime) -> usize {
        let later = self.order.partition_point(|sample| {
            MediaTime::new(self.samples[*sample as usize].shown, self.timescale) <= at
        });
        later.saturating_sub(1).max(self.first_shown)
    }

    /// The sync sample a sample's decode starts from.
    pub fn sync_before(&self, sample: usize) -> usize {
        (0..=sample)
            .rev()
            .find(|candidate| self.samples[*candidate].is_sync)
            .unwrap_or(0)
    }

    /// Where to start decoding for a frame. A frame shown before its sync sample leans on the
    /// pictures before that one (an open group of pictures), so its decode starts one earlier.
    pub fn decode_start(&self, rank: usize) -> usize {
        let sync = self.sync_before(self.sample_of(rank));
        if rank < self.rank_of(sync) && sync > 0 {
            self.sync_before(sync - 1)
        } else {
            sync
        }
    }

    /// How many frames a decoder may hold back until those shown before them are decoded.
    pub fn reorder_depth(&self) -> usize {
        self.ranks
            .iter()
            .enumerate()
            .map(|(sample, rank)| sample.saturating_sub(*rank as usize))
            .max()
            .unwrap_or(0)
    }

    pub fn nominal_fps(&self) -> f64 {
        let shown = self.len() - self.first_shown;
        let length = self.end(self.len() - 1).minus(self.start(self.first_shown));
        if length > MediaTime::ZERO {
            shown as f64 / length.seconds()
        } else {
            0.0
        }
    }
}

fn fragmented() -> MediaError {
    MediaError::unsupported("a fragmented file")
}

/// Walks the top-level boxes to `moov`, one small read each, so it may sit behind any amount of
/// media.
fn movie_header(source: &dyn ByteSource) -> Result<Vec<u8>, MediaError> {
    let mut at = 0;
    for _ in 0..MAX_TOP_LEVEL_BOXES {
        let mut bytes = [0; 16];
        let count = source.read_up_to(at, &mut bytes)?;
        let remaining = source.len().saturating_sub(at);
        let Some(header) = Header::read(&bytes[..count], remaining) else {
            break;
        };
        if header.size < header.length || header.size > remaining {
            return Err(damaged("a box is cut off"));
        }
        match &header.kind {
            b"moof" => return Err(fragmented()),
            b"moov" if header.size > MAX_MOVIE_HEADER => {
                return Err(damaged("header box is implausibly large"));
            }
            b"moov" => {
                let length = (header.size - header.length) as usize;
                return Ok(source.read_range(at + header.length, length)?);
            }
            _ => at += header.size,
        }
    }
    Err(damaged("no movie header (moov)"))
}

fn largest_picture(moov: &[u8]) -> Option<(&[u8], Entry)> {
    let mut largest: Option<(&[u8], Entry)> = None;
    for trak in boxes(moov).iter().filter(|atom| &atom.kind == b"trak") {
        let Some(entry) = Entry::of_track(trak.body) else {
            continue;
        };
        if largest
            .as_ref()
            .is_none_or(|(_, best)| entry.area() > best.area())
        {
            largest = Some((trak.body, entry));
        }
    }
    largest
}

/// The turn in the track's display matrix, when it is nothing but a turn.
fn rotation(trak: &[u8]) -> Result<Rotation, MediaError> {
    const ONE: i32 = 0x1_0000;
    const MINUS_ONE: i32 = -ONE;
    let Some(tkhd) = child(trak, b"tkhd") else {
        return Ok(Rotation::None);
    };
    let matrix_at = if tkhd.first() == Some(&1) { 52 } else { 40 };
    let Some(matrix) = tkhd.get(matrix_at..matrix_at + 36) else {
        return Ok(Rotation::None);
    };
    let cell = |index: usize| be32(matrix, index * 4).unwrap_or(0) as i32;
    match [cell(0), cell(1), cell(3), cell(4)] {
        [ONE, 0, 0, ONE] => Ok(Rotation::None),
        [0, ONE, MINUS_ONE, 0] => Ok(Rotation::Clockwise90),
        [MINUS_ONE, 0, 0, MINUS_ONE] => Ok(Rotation::Half),
        [0, MINUS_ONE, ONE, 0] => Ok(Rotation::Clockwise270),
        _ => Err(MediaError::unsupported(
            "a picture that is flipped or scaled",
        )),
    }
}

#[cfg(test)]
mod tests;

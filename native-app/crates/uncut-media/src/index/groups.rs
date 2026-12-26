//! Groups of pictures: where a decoder can jump to, and where another one can take over.

use std::iter;

use super::{VideoCodec, VideoIndex};
use crate::bytes::ByteSource;

const AVC_REFRESH: u8 = 5;
/// From BLA to IDR. The one after them, CRA, may lean on pictures from before.
const HEVC_REFRESH: std::ops::RangeInclusive<u8> = 16..=20;
const MOST_UNITS: usize = 64;

/// A unit of an H.264 or HEVC stream.
pub(super) struct Unit {
    /// Its first byte, which tells its kind.
    pub first: u8,
    pub at: u64,
    pub length: u64,
}

impl Unit {
    /// Reads the length at `at` and the byte behind it.
    fn read(bytes: &dyn ByteSource, at: u64, length_bytes: usize) -> Option<Self> {
        let mut start = [0; 5];
        let start = &mut start[..=length_bytes];
        let is_whole = bytes.read_up_to(at, start).ok()? == start.len();
        let (first, length) = start.split_last().filter(|_| is_whole)?;
        Some(Self {
            first: *first,
            at: at.saturating_add(length_bytes as u64),
            length: length
                .iter()
                .fold(0, |length, byte| length << 8 | u64::from(*byte)),
        })
    }
}

impl VideoIndex {
    /// Whether a decode from this sample on forgets everything before it, so that the same
    /// decoder can jump here. The sync sample of an open group of pictures doesn't do that.
    pub fn forgets_the_past(&self, bytes: &dyn ByteSource, sample: usize) -> bool {
        match self.entry.codec {
            VideoCodec::ProRes => true,
            VideoCodec::H264 => self.has_unit(bytes, sample, 4, |byte| byte & 31 == AVC_REFRESH),
            VideoCodec::Hevc => self.has_unit(bytes, sample, 21, |byte| {
                HEVC_REFRESH.contains(&(byte >> 1 & 63))
            }),
            VideoCodec::Av1 => false,
        }
    }

    fn has_unit(
        &self,
        bytes: &dyn ByteSource,
        sample: usize,
        length_at: usize,
        is_wanted: impl Fn(u8) -> bool,
    ) -> bool {
        self.units(bytes, sample, length_at)
            .any(|unit| is_wanted(unit.first))
    }

    /// The first units of a sample. `length_at` is where the codec's record tells how many bytes
    /// the lengths before the units have.
    pub(super) fn units<'a>(
        &self,
        bytes: &'a dyn ByteSource,
        sample: usize,
        length_at: usize,
    ) -> impl Iterator<Item = Unit> + use<'a> {
        let length_bytes = self.entry.configuration.get(length_at);
        let length_bytes = length_bytes.map(|bytes| usize::from(bytes & 3) + 1);
        let place = self.samples[sample];
        let (mut at, end) = (place.offset, place.offset.saturating_add(place.size.into()));
        let units = iter::from_fn(move || {
            let unit = Unit::read(bytes, at, length_bytes?).filter(|_| at < end)?;
            at = unit.at.saturating_add(unit.length);
            Some(unit)
        });
        units.take(MOST_UNITS)
    }

    /// Whether a new decoder can take over at this sample, and the sync sample it has to decode
    /// first. In an open group that is after the frames that lean on the group before.
    pub fn handover(&self, sample: usize) -> Option<usize> {
        let sync = self.sync_before(sample);
        let end = (sample + 1..self.len())
            .find(|next| self.samples[*next].is_sync)
            .unwrap_or(self.len());
        let leans_back = |sample: &usize| self.rank_of(*sample) < self.rank_of(sync);
        let is_after_leaning = sync + 1 < sample && (sync + 1..sample).all(|it| leans_back(&it));
        let is_settled = !(sample..end).any(|sample| leans_back(&sample));
        ((sample == sync || is_after_leaning) && is_settled).then_some(sync)
    }
}

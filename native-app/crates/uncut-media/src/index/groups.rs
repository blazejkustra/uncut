//! Groups of pictures: where a decoder can jump to, and where another one can take over.

use super::{VideoCodec, VideoIndex};
use crate::bytes::ByteSource;

const AVC_REFRESH: u8 = 5;
/// From BLA to IDR. The one after them, CRA, may lean on pictures from before.
const HEVC_REFRESH: std::ops::RangeInclusive<u8> = 16..=20;
const MOST_UNITS: usize = 64;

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

    /// Looks at the first byte of each unit of a sample. `length_at` is where the codec's record
    /// tells how many bytes the lengths before the units have.
    fn has_unit(
        &self,
        bytes: &dyn ByteSource,
        sample: usize,
        length_at: usize,
        is_wanted: impl Fn(u8) -> bool,
    ) -> bool {
        let Some(length_bytes) = self.entry.configuration.get(length_at) else {
            return false;
        };
        let length_bytes = usize::from(length_bytes & 3) + 1;
        let place = self.samples[sample];
        let (mut at, end) = (place.offset, place.offset.saturating_add(place.size.into()));
        for _ in 0..MOST_UNITS {
            let mut start = [0; 5];
            let start = &mut start[..=length_bytes];
            if at >= end
                || !matches!(bytes.read_up_to(at, start), Ok(count) if count == start.len())
            {
                return false;
            }
            let (length, first) = start.split_at(length_bytes);
            if is_wanted(first[0]) {
                return true;
            }
            let length = length
                .iter()
                .fold(0, |length, byte| length << 8 | u64::from(*byte));
            at = at.saturating_add(length_bytes as u64 + length);
        }
        false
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

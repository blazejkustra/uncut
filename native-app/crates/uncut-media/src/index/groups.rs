//! Groups of pictures: where a decoder can jump to, and where another one can take over.

use std::iter;
use std::ops::{Range, RangeInclusive};

use super::{VideoCodec, VideoIndex};
use crate::bytes::ByteSource;

const AVC_REFRESH: u8 = 5;
/// From BLA to IDR. The one after them, CRA, may lean on pictures from before.
const HEVC_REFRESH: RangeInclusive<u8> = 16..=20;
const MOST_UNITS: usize = 64;
const AVC_PICTURE: RangeInclusive<u8> = 1..=5;
/// Pictures of a sub-layer from which on nothing looks back at the sub-layer, or a higher one.
const HEVC_SWITCH: RangeInclusive<u8> = 2..=3;
/// Units with other numbers aren't pictures.
const HEVC_PICTURES: u8 = 32;
/// Up to here an even number means that no later picture of the same sub-layer looks at this one.
const HEVC_TRAILING: u8 = 16;

/// A unit of an H.264 or HEVC stream.
pub(super) struct Unit {
    /// Its first byte, which tells its kind.
    pub first: u8,
    pub second: u8,
    pub at: u64,
    pub length: u64,
}

impl Unit {
    /// Reads the length at `at` and the byte behind it.
    fn read(bytes: &dyn ByteSource, at: u64, length_bytes: usize) -> Option<Self> {
        let mut start = [0; 6];
        let count = bytes.read_up_to(at, &mut start[..length_bytes + 2]).ok()?;
        let (length, unit) = start.split_at(length_bytes);
        (count > length_bytes).then_some(Self {
            first: unit[0],
            second: unit[1],
            at: at.saturating_add(length_bytes as u64),
            length: length
                .iter()
                .fold(0, |length, byte| length << 8 | u64::from(*byte)),
        })
    }
}

/// What a picture says of those that look at it.
#[derive(Clone, Copy)]
struct Standing {
    /// Its temporal sub-layer. Pictures look only at their own and lower ones.
    layer: u8,
    is_switch: bool,
    /// No other picture looks at it.
    is_unused: bool,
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

    /// Those of the samples `before` that no sample after them looks at, not even through others. A
    /// decoder that is after a later picture can leave them out.
    pub fn needless(&self, bytes: &dyn ByteSource, before: Range<usize>) -> Vec<usize> {
        let standing = |sample| self.standing(bytes, sample);
        let switched_into = |one: Standing| one.is_switch.then_some(one.layer);
        let mut lowest = standing(before.end).and_then(switched_into);
        let mut needless = Vec::new();
        for sample in before.rev() {
            let Some(one) = standing(sample) else {
                continue;
            };
            if one.is_unused || lowest.is_some_and(|lowest| one.layer >= lowest) {
                needless.push(sample);
            }
            lowest = lowest.into_iter().chain(switched_into(one)).min();
        }
        needless
    }

    fn standing(&self, bytes: &dyn ByteSource, sample: usize) -> Option<Standing> {
        match self.entry.codec {
            VideoCodec::H264 => {
                let mut units = self.units(bytes, sample, 4);
                let unit = units.find(|unit| AVC_PICTURE.contains(&(unit.first & 31)))?;
                Some(Standing {
                    layer: 0,
                    is_switch: false,
                    is_unused: unit.first >> 5 & 3 == 0,
                })
            }
            VideoCodec::Hevc => {
                let mut units = self.units(bytes, sample, 21);
                let unit = units.find(|unit| hevc_kind(unit) < HEVC_PICTURES)?;
                let kind = hevc_kind(&unit);
                let layer = (unit.second & 7).checked_sub(1)?;
                // Of the whole stream, 0 when the file doesn't know.
                let layers = self.entry.configuration.get(21)? >> 3 & 7;
                Some(Standing {
                    layer,
                    is_switch: HEVC_SWITCH.contains(&kind),
                    is_unused: kind < HEVC_TRAILING
                        && kind.is_multiple_of(2)
                        && layer + 1 == layers,
                })
            }
            VideoCodec::ProRes | VideoCodec::Av1 => None,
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

fn hevc_kind(unit: &Unit) -> u8 {
    unit.first >> 1 & 63
}

//! Fragmented files keep their frame durations in `moof` boxes behind an empty sample table.

use std::collections::HashMap;

use crate::isobmff::{Atom, Kind, be32, be64, boxes, child, is_version1};

const MAX_SAMPLES_PER_RUN: usize = 1_000_000;

/// How many frames have each duration, in the track's time units.
pub type DurationCounts = HashMap<u32, u64>;

#[derive(Default)]
pub struct Fragments {
    /// The whole length in the movie's time units.
    pub total: Option<u64>,
    pub default_durations: HashMap<u32, u32>,
    pub lengths: HashMap<u32, u64>,
    pub counts: HashMap<u32, DurationCounts>,
}

impl Fragments {
    pub fn read(moov: &[u8], moofs: &[Vec<u8>]) -> Self {
        let mut fragments = Self::default();
        if let Some(mvex) = child(moov, b"mvex") {
            fragments.read_defaults(mvex);
        }
        for moof in moofs {
            for traf in named(moof, b"traf") {
                fragments.read_track_fragment(traf.body);
            }
        }
        fragments
    }

    fn read_defaults(&mut self, mvex: &[u8]) {
        if let Some(mehd) = child(mvex, b"mehd") {
            self.total = if is_version1(mehd) {
                be64(mehd, 4)
            } else {
                be32(mehd, 4).map(u64::from)
            };
        }
        for trex in named(mvex, b"trex") {
            if let (Some(track), Some(duration)) = (be32(trex.body, 4), be32(trex.body, 12)) {
                self.default_durations.insert(track, duration);
            }
        }
    }

    fn read_track_fragment(&mut self, traf: &[u8]) {
        let Some(tfhd) = child(traf, b"tfhd") else {
            return;
        };
        let Some(track) = be32(tfhd, 4) else {
            return;
        };
        let default = fragment_default(tfhd)
            .or_else(|| self.default_durations.get(&track).copied())
            .unwrap_or(0);
        for trun in named(traf, b"trun") {
            let counts = self.counts.entry(track).or_default();
            let length = self.lengths.entry(track).or_default();
            for duration in run_durations(trun.body, default) {
                *length = length.saturating_add(u64::from(duration));
                *counts.entry(duration).or_default() += 1;
            }
        }
    }
}

fn named<'a>(data: &'a [u8], kind: &'static Kind) -> impl Iterator<Item = Atom<'a>> {
    boxes(data)
        .into_iter()
        .filter(move |atom| atom.kind == *kind)
}

fn flags(body: &[u8]) -> u32 {
    be32(body, 0).unwrap_or(0) & 0x00FF_FFFF
}

/// The optional fields before the default duration: base offset (8 bytes), description index (4).
fn fragment_default(tfhd: &[u8]) -> Option<u32> {
    let flags = flags(tfhd);
    let base_offset = if flags & 0x01 != 0 { 8 } else { 0 };
    let description = if flags & 0x02 != 0 { 4 } else { 0 };
    (flags & 0x08 != 0)
        .then(|| be32(tfhd, 8 + base_offset + description))
        .flatten()
}

fn run_durations(trun: &[u8], default: u32) -> impl Iterator<Item = u32> {
    let flags = flags(trun);
    let count = be32(trun, 4).unwrap_or(0) as usize;
    let present = |bits: &[u32]| bits.iter().filter(|bit| flags & **bit != 0).count() * 4;
    let first = 8 + present(&[0x001, 0x004]);
    let stride = present(&[0x100, 0x200, 0x400, 0x800]);
    let has_durations = flags & 0x100 != 0;
    (0..count.min(MAX_SAMPLES_PER_RUN)).map_while(move |index| {
        if has_durations {
            be32(trun, first + index * stride)
        } else {
            Some(default)
        }
    })
}

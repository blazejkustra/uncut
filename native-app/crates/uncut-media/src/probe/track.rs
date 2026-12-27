//! One `trak` box of a movie, as far as a probe needs it.

use crate::isobmff::{Kind, be16, be32, be64, boxes, child, descendant, is_version1, versioned32};
use crate::probe::codec;
use crate::probe::fragments::{DurationCounts, Fragments};

const MAX_EDITS: usize = 4096;
const MAX_DURATION_RUNS: usize = 1_000_000;
const VISUAL_ENTRY_FIELDS: usize = 78;
const SOUND_ENTRY_FIELDS: usize = 28;
const ONE: i64 = 0x1_0000;

#[derive(Default)]
pub struct Track {
    pub handler: Kind,
    pub timescale: u32,
    pub codec: Option<Kind>,
    pub profile: Option<String>,
    pub object_type: Option<u8>,
    pub width: u32,
    pub height: u32,
    pub rotation: u32,
    pub mirrored: bool,
    id: u32,
    length: u64,
    /// What the sample table holds.
    listed: u64,
    durations: DurationCounts,
    /// What the edit list plays, in the movie's time units.
    edited: Option<u64>,
}

impl Track {
    pub fn read(trak: &[u8]) -> Self {
        let mut track = Self::default();
        if let Some(tkhd) = child(trak, b"tkhd") {
            track.id = versioned32(tkhd, 12, 20).unwrap_or(0);
            (track.rotation, track.mirrored) = orientation(tkhd);
        }
        track.edited = descendant(trak, &[b"edts", b"elst"]).and_then(edited_length);
        let Some(mdia) = child(trak, b"mdia") else {
            return track;
        };
        if let Some(mdhd) = child(mdia, b"mdhd") {
            track.timescale = versioned32(mdhd, 12, 20).unwrap_or(0);
            track.length = full_length(mdhd, 16, 24);
        }
        if let Some(handler) = child(mdia, b"hdlr").and_then(|hdlr| hdlr.get(8..12)) {
            track.handler.copy_from_slice(handler);
        }
        if let Some(stbl) = descendant(mdia, &[b"minf", b"stbl"]) {
            track.read_description(stbl);
            track.durations = child(stbl, b"stts")
                .map(duration_counts)
                .unwrap_or_default();
            let lengths = track.durations.iter();
            let lengths = lengths.map(|(duration, count)| u64::from(*duration) * count);
            track.listed = lengths.fold(0, u64::saturating_add);
        }
        track
    }

    fn read_description(&mut self, stbl: &[u8]) {
        let entries = child(stbl, b"stsd").and_then(|stsd| stsd.get(8..));
        let Some(entry) = entries.and_then(|entries| boxes(entries).into_iter().next()) else {
            return;
        };
        self.codec = Some(entry.kind);
        match &self.handler {
            b"vide" => self.read_picture_entry(entry.body),
            b"soun" => self.object_type = sound_object_type(entry.body),
            _ => {}
        }
    }

    fn read_picture_entry(&mut self, entry: &[u8]) {
        self.width = be16(entry, 24).unwrap_or(0).into();
        self.height = be16(entry, 26).unwrap_or(0).into();
        let extensions = entry.get(VISUAL_ENTRY_FIELDS..).unwrap_or_default();
        self.profile = if let Some(configuration) = child(extensions, b"hvcC") {
            let profile = configuration.get(1);
            profile.map(|byte| codec::hevc_profile(byte & 0x1F))
        } else {
            let configuration = child(extensions, b"avcC");
            let profile = configuration.and_then(|configuration| configuration.get(1));
            profile.map(|byte| codec::avc_profile(*byte))
        };
    }

    /// Fills in what a fragmented file's empty sample table lacks.
    pub fn complete(&mut self, fragments: &Fragments, movie_scale: u32) {
        let summed = fragments.lengths.get(&self.id).copied();
        let summed = summed.filter(|length| *length > 0);
        if self.length != 0 && !self.durations.is_empty() {
            if let Some(more) = summed.filter(|_| self.length <= self.listed) {
                self.append(more, movie_scale);
            }
            return;
        }
        if let Some(length) = summed {
            self.length = length;
        } else if let Some(total) = fragments.total
            && movie_scale > 0
            && self.timescale > 0
        {
            let length = u128::from(total) * u128::from(self.timescale) / u128::from(movie_scale);
            self.length = length as u64;
        }
        if !self.durations.is_empty() {
            return;
        }
        if let Some(counts) = fragments.counts.get(&self.id) {
            self.durations = counts.clone();
        } else if let Some(duration) = fragments.default_durations.get(&self.id)
            && *duration > 0
        {
            self.durations.insert(*duration, 1);
        }
    }

    /// A recording that was cut off lists its first second and has the rest in fragments.
    fn append(&mut self, more: u64, movie_scale: u32) {
        self.length = self.length.saturating_add(more);
        if let Some(edited) = self.edited.filter(|edited| *edited > 0)
            && self.timescale > 0
        {
            let more = u128::from(more) * u128::from(movie_scale) / u128::from(self.timescale);
            self.edited = Some(edited.saturating_add(more as u64));
        }
    }

    /// The media's length, or what the edit list plays of it when that is shorter: AAC tracks
    /// start with samples nobody should hear.
    pub fn seconds(&self, movie_scale: u32) -> Option<f64> {
        if self.timescale == 0 || self.length == 0 {
            return None;
        }
        let timescale = f64::from(self.timescale);
        let whole = self.length as f64;
        let units = match self.edited {
            Some(edited) if edited > 0 && movie_scale > 0 => {
                whole.min(edited as f64 * timescale / f64::from(movie_scale))
            }
            _ => whole,
        };
        Some(units / timescale)
    }

    /// The duration most frames have, the shortest when several are as common.
    pub fn usual_duration(&self) -> Option<u32> {
        let usual = self
            .durations
            .iter()
            .max_by_key(|(duration, count)| (**count, std::cmp::Reverse(**duration)));
        usual.map(|(duration, _)| *duration)
    }

    pub fn area(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

fn full_length(body: &[u8], version0: usize, version1: usize) -> u64 {
    let length = if is_version1(body) {
        be64(body, version1)
    } else {
        be32(body, version0).map(u64::from)
    };
    length.unwrap_or(0)
}

/// Clockwise degrees and whether the picture is flipped. A flip is undone before the turn is read,
/// so that a mirrored picture doesn't look like one turned by 180 degrees.
fn orientation(tkhd: &[u8]) -> (u32, bool) {
    let matrix = if is_version1(tkhd) { 52 } else { 40 };
    let cell = |index: usize, default: i64| {
        be32(tkhd, matrix + index * 4).map_or(default, |value| i64::from(value as i32))
    };
    let (mut a, mut b, c, d) = (cell(0, ONE), cell(1, 0), cell(3, 0), cell(4, ONE));
    let is_mirrored = a * d - b * c < 0;
    if is_mirrored {
        (a, b) = (-a, -b);
    }
    let degrees = (b as f64).atan2(a as f64).to_degrees().round() as i64;
    (degrees.rem_euclid(360) as u32, is_mirrored)
}

/// The sum of the edits that play something. An empty edit only delays the track.
fn edited_length(elst: &[u8]) -> Option<u64> {
    let is_wide = is_version1(elst);
    let count = be32(elst, 4).unwrap_or(0) as usize;
    let mut length = None;
    for index in 0..count.min(MAX_EDITS) {
        let edit = if is_wide {
            let at = 8 + index * 20;
            be64(elst, at).zip(be64(elst, at + 8).map(|start| start as i64))
        } else {
            let at = 8 + index * 12;
            let start = be32(elst, at + 4).map(|start| i64::from(start as i32));
            be32(elst, at).map(u64::from).zip(start)
        };
        let Some((duration, media_start)) = edit else {
            break;
        };
        if media_start >= 0 {
            length = Some(length.unwrap_or(0_u64).saturating_add(duration));
        }
    }
    length
}

fn duration_counts(stts: &[u8]) -> DurationCounts {
    let mut counts = DurationCounts::new();
    let runs = be32(stts, 4).unwrap_or(0) as usize;
    for index in 0..runs.min(MAX_DURATION_RUNS) {
        let run = be32(stts, 8 + index * 8).zip(be32(stts, 12 + index * 8));
        let Some((count, duration)) = run else {
            break;
        };
        if count > 0 && duration > 0 {
            *counts.entry(duration).or_default() += u64::from(count);
        }
    }
    counts
}

/// QuickTime versions 1 and 2 of a sound entry have more fields before the extension boxes, and
/// may nest `esds` inside a `wave` box.
fn sound_object_type(entry: &[u8]) -> Option<u8> {
    let more = match be16(entry, 8) {
        Some(1) => 16,
        Some(2) => 36,
        _ => 0,
    };
    let extensions = entry.get(SOUND_ENTRY_FIELDS + more..)?;
    child(extensions, b"esds")
        .and_then(codec::object_type)
        .or_else(|| descendant(extensions, &[b"wave", b"esds"]).and_then(codec::object_type))
}

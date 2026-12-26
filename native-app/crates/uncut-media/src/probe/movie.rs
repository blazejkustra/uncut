//! MP4, MOV, M4A and HEIC. Boxes are skipped by their sizes, so a sound or picture of any length
//! costs one small read.

use crate::bytes::ByteSource;
use crate::isobmff::{
    Kind, be32, be64, boxes, child, damaged, is_version1, read_header, versioned32,
};
use crate::probe::fragments::Fragments;
use crate::probe::track::Track;
use crate::probe::{Probe, Via, codec, image};
use crate::time::gcd;
use crate::{MediaError, MediaKind};

const MAX_HEADER_BOX: u64 = 256 * 1024 * 1024;
const MAX_FRAGMENT: u64 = 16 * 1024 * 1024;
/// A file of millions of tiny boxes isn't media.
const MAX_TOP_LEVEL_BOXES: usize = 10_000;
const SECONDS_1904_TO_1970: u64 = 2_082_844_800;

const FIRST_BOXES: [&Kind; 10] = [
    b"ftyp", b"moov", b"mdat", b"wide", b"free", b"skip", b"meta", b"pnot", b"uuid", b"styp",
];

pub fn starts_file(kind: &[u8]) -> bool {
    FIRST_BOXES.iter().any(|known| known.as_slice() == kind)
}

#[derive(Default)]
struct TopLevel {
    brand: Option<Kind>,
    moov: Option<Vec<u8>>,
    is_fragmented: bool,
    meta: Option<Vec<u8>>,
    moofs: Vec<Vec<u8>>,
}

impl TopLevel {
    fn read(source: &dyn ByteSource) -> Result<Self, MediaError> {
        let mut found = Self::default();
        let mut at = 0;
        let mut walked = 0;
        while let Some(header) = read_header(source, at)? {
            walked += 1;
            if walked > MAX_TOP_LEVEL_BOXES {
                return Err(damaged("too many boxes"));
            }
            if header.size < header.length {
                return Err(damaged("box smaller than its header"));
            }
            let remaining = source.len().saturating_sub(at);
            let body = (header.size - header.length).min(remaining.saturating_sub(header.length));
            found.keep(source, header.kind, at + header.length, body)?;
            if found.is_complete() {
                break;
            }
            match at.checked_add(header.size) {
                Some(next) => at = next,
                None => break,
            }
        }
        Ok(found)
    }

    fn keep(
        &mut self,
        source: &dyn ByteSource,
        kind: Kind,
        at: u64,
        length: u64,
    ) -> Result<(), MediaError> {
        let limit = match &kind {
            b"ftyp" | b"moov" | b"meta" => MAX_HEADER_BOX,
            b"moof" if self.is_fragmented => MAX_FRAGMENT,
            _ => return Ok(()),
        };
        if length > limit {
            return Err(damaged("header box is implausibly large"));
        }
        let body = source.read_range(at, length as usize)?;
        match &kind {
            b"ftyp" => self.brand = body.get(..4).and_then(|brand| brand.try_into().ok()),
            b"moov" => {
                self.is_fragmented = child(&body, b"mvex").is_some();
                self.moov = Some(body);
            }
            b"moof" => self.moofs.push(body),
            _ => self.meta = Some(body),
        }
        Ok(())
    }

    fn is_complete(&self) -> bool {
        self.brand.is_some() && self.moov.is_some() && !self.is_fragmented
    }

    fn container(&self) -> &'static str {
        match self.brand.as_ref() {
            None | Some(b"qt  ") => "mov",
            Some(b"M4A " | b"M4B ") => "m4a",
            Some(b"heic" | b"heix" | b"mif1" | b"msf1" | b"heim" | b"hevc") => "heic",
            Some(_) => "mp4",
        }
    }
}

pub fn probe(source: &dyn ByteSource) -> Result<Probe, MediaError> {
    let file = TopLevel::read(source)?;
    match (&file.moov, &file.meta) {
        (Some(moov), _) => from_movie(moov, &file.moofs, file.container()),
        (None, Some(meta)) if file.container() == "heic" => image::heic(meta),
        _ => Err(damaged("no movie header (moov)")),
    }
}

#[derive(Default)]
struct MovieHeader {
    created: u64,
    timescale: u32,
    length: u64,
}

impl MovieHeader {
    fn read(moov: &[u8]) -> Self {
        let Some(mvhd) = child(moov, b"mvhd") else {
            return Self::default();
        };
        let wide = |version0, version1| {
            if is_version1(mvhd) {
                be64(mvhd, version1)
            } else {
                be32(mvhd, version0).map(u64::from)
            }
        };
        Self {
            created: wide(4, 4).unwrap_or(0),
            timescale: versioned32(mvhd, 12, 20).unwrap_or(0),
            length: wide(16, 24).unwrap_or(0),
        }
    }

    fn seconds(&self, fragments: &Fragments) -> Option<f64> {
        let length = match self.length {
            0 => fragments.total.unwrap_or(0),
            length => length,
        };
        (self.timescale > 0 && length > 0).then(|| length as f64 / f64::from(self.timescale))
    }
}

fn from_movie(moov: &[u8], moofs: &[Vec<u8>], container: &str) -> Result<Probe, MediaError> {
    let header = MovieHeader::read(moov);
    let fragments = Fragments::read(moov, moofs);
    let mut tracks: Vec<Track> = boxes(moov)
        .iter()
        .filter(|atom| &atom.kind == b"trak")
        .map(|atom| Track::read(atom.body))
        .collect();
    for track in &mut tracks {
        track.complete(&fragments, header.timescale);
    }

    // Cameras such as DJI's store a small preview beside the picture.
    let picture = tracks
        .iter()
        .filter(|track| &track.handler == b"vide" && track.codec.is_some())
        .max_by_key(|track| track.area());
    let sound = tracks.iter().find(|track| &track.handler == b"soun");
    let (kind, main) = match (picture, sound) {
        (Some(picture), _) => (MediaKind::Video, picture),
        (None, Some(sound)) => (MediaKind::Audio, sound),
        (None, None) => return Err(MediaError::unsupported("no video or audio track")),
    };

    let mut probe = Probe {
        // The track's own clock is the precise one: the movie's often counts milliseconds.
        duration_seconds: main
            .seconds(header.timescale)
            .or_else(|| header.seconds(&fragments)),
        has_audio: sound.is_some(),
        audio_codec: sound.and_then(|sound| Some(codec::audio(sound.codec?, sound.object_type))),
        creation_time: iso_time(header.created),
        ..Probe::new(kind, container, Via::Headers)
    };
    if let Some(picture) = picture {
        describe_picture(&mut probe, picture);
    }
    Ok(probe)
}

fn describe_picture(probe: &mut Probe, track: &Track) {
    probe.width = Some(track.width);
    probe.height = Some(track.height);
    probe.video_codec = track.codec.map(codec::video);
    probe.video_profile = track.profile.clone();
    probe.rotation = Some(track.rotation);
    probe.mirrored = track.mirrored;
    if let Some(duration) = track.usual_duration()
        && track.timescale > 0
    {
        let (scale, duration) = (u64::from(track.timescale), u64::from(duration));
        let common = gcd(scale, duration).max(1);
        probe.set_rate(scale / common, duration / common);
    }
}

/// Seconds since 1904, QuickTime's first day, as "2026-10-10T11:22:28Z". Zero means unset.
fn iso_time(seconds: u64) -> Option<String> {
    let unix = seconds.checked_sub(SECONDS_1904_TO_1970)?;
    let (days, seconds) = (unix / 86_400, unix % 86_400);
    let (year, month, day) = civil_date(days);
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

/// Howard Hinnant's `civil_from_days`, for days since 1970.
fn civil_date(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests;

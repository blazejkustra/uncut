//! The sample entry of a video track: its codec, size, colours and decoder configuration.

use crate::colour::{Colour, UNSPECIFIED};
use crate::index::mastering::peak_of_display;
use crate::index::parameters::{self, ColourTags};
use crate::isobmff::{Atom, Kind, be16, be32, boxes, child, descendant};

const PICTURE_FIELDS: usize = 78;
const ALPHA_DEPTH: u16 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    Hevc,
    ProRes,
    Av1,
}

/// The first and only description of a track's samples.
#[derive(Clone, Debug)]
pub struct Entry {
    pub codec: VideoCodec,
    /// The entry as it is in the file, with its header.
    pub bytes: Vec<u8>,
    /// The `avcC`, `hvcC` or `av1C` record. ProRes has none.
    pub configuration: Vec<u8>,
    pub size: (u32, u32),
    /// Nothing when neither the container nor the stream could be read.
    pub colour: Option<ColourTags>,
    /// What the container says of the display the film was made on, in nits.
    pub mastering_peak: Option<f32>,
    pub reference_frames: u32,
    pub bit_depth: u8,
    pub has_alpha: bool,
}

impl Entry {
    pub fn of_track(trak: &[u8]) -> Option<Self> {
        if descendant(trak, &[b"mdia", b"hdlr"])?.get(8..12)? != b"vide" {
            return None;
        }
        let descriptions = descendant(trak, &[b"mdia", b"minf", b"stbl", b"stsd"])?;
        // One decoder can't be set up for a track whose codec changes on the way.
        if be32(descriptions, 4)? != 1 {
            return None;
        }
        Self::read(boxes(descriptions.get(8..)?).first()?)
    }

    fn read(atom: &Atom) -> Option<Self> {
        let extensions = atom.body.get(PICTURE_FIELDS..)?;
        let record = |kind: &Kind| child(extensions, kind).map(<[u8]>::to_vec);
        let tags = child(extensions, b"colr").map_or_else(ColourTags::default, container_colour);
        let mut entry = Self {
            codec: VideoCodec::ProRes,
            bytes: atom.whole.to_vec(),
            configuration: Vec::new(),
            size: (be16(atom.body, 24)?.into(), be16(atom.body, 26)?.into()),
            colour: (tags != ColourTags::default()).then_some(tags),
            mastering_peak: child(extensions, b"mdcv").and_then(peak_of_display),
            reference_frames: 0,
            bit_depth: 10,
            has_alpha: false,
        };
        let stream = match &atom.kind {
            b"avc1" => {
                entry.codec = VideoCodec::H264;
                entry.configuration = record(b"avcC")?;
                entry.bit_depth = avc_bit_depth(&entry.configuration).unwrap_or(10);
                parameters::avc(&entry.configuration)
            }
            b"hvc1" | b"hev1" => {
                entry.codec = VideoCodec::Hevc;
                entry.configuration = record(b"hvcC")?;
                entry.bit_depth = 8 + entry.configuration.get(17).map_or(0, |depth| depth & 7);
                parameters::hevc(&entry.configuration)
            }
            b"av01" => {
                entry.codec = VideoCodec::Av1;
                entry.configuration = record(b"av1C")?;
                let is_deep = entry.configuration.get(2)? & 0x40 != 0;
                entry.bit_depth = if is_deep { 10 } else { 8 };
                entry.reference_frames = 8;
                return Some(entry);
            }
            b"ap4h" | b"ap4x" => {
                entry.has_alpha = be16(atom.body, 74)? == ALPHA_DEPTH;
                return Some(entry);
            }
            b"apch" | b"apcn" | b"apcs" | b"apco" => return Some(entry),
            _ => return None,
        };
        entry.codec_string()?;
        if let Some(stream) = stream {
            entry.colour = Some(tags.over(stream.colour));
            entry.reference_frames = stream.reference_frames;
        }
        Some(entry)
    }

    pub fn area(&self) -> u64 {
        u64::from(self.size.0) * u64::from(self.size.1)
    }

    pub fn frame_colour(&self) -> Colour {
        let tags = self.colour.unwrap_or_default();
        Colour {
            primaries: tags.primaries.unwrap_or(UNSPECIFIED),
            transfer: tags.transfer.unwrap_or(UNSPECIFIED),
            matrix: tags.matrix.unwrap_or(UNSPECIFIED),
            is_full_range: tags.is_full_range.unwrap_or(false),
        }
    }

    /// The codec string of RFC 6381, such as `avc1.640028` or `hvc1.2.4.L153.B0`.
    pub fn codec_string(&self) -> Option<String> {
        let kind = std::str::from_utf8(self.bytes.get(4..8)?).ok()?;
        let record = &self.configuration;
        match self.codec {
            VideoCodec::H264 => {
                let [1, profile, flags, level, ..] = record[..] else {
                    return None;
                };
                Some(format!("avc1.{profile:02x}{flags:02x}{level:02x}"))
            }
            VideoCodec::Hevc => hevc_codec_string(kind, record),
            VideoCodec::ProRes | VideoCodec::Av1 => Some(kind.to_string()),
        }
    }
}

fn hevc_codec_string(kind: &str, record: &[u8]) -> Option<String> {
    let level = *record.get(12)?;
    let space = ["", "A", "B", "C"][usize::from(record[1] >> 6)];
    let profile = record[1] & 0x1F;
    let tier = if record[1] >> 5 & 1 == 1 { "H" } else { "L" };
    let compatibility = be32(record, 2)?.reverse_bits();
    let mut text = format!("{kind}.{space}{profile}.{compatibility:X}.{tier}{level}");
    let constraints = &record[6..12];
    let last = constraints.iter().rposition(|byte| *byte != 0);
    for byte in &constraints[..last.map_or(0, |last| last + 1)] {
        text += &format!(".{byte:X}");
    }
    Some(text)
}

/// Profiles above High carry their depth at the end of the record.
fn avc_bit_depth(record: &[u8]) -> Option<u8> {
    let profile = *record.get(1)?;
    if !matches!(profile, 110 | 122 | 244) {
        return Some(8);
    }
    let mut at = 6;
    let units = record.get(5)? & 0x1F;
    for _ in 0..units {
        at += 2 + usize::from(be16(record, at)?);
    }
    let units = *record.get(at)?;
    at += 1;
    for _ in 0..units {
        at += 2 + usize::from(be16(record, at)?);
    }
    Some(record.get(at + 1).map_or(10, |byte| 8 + (byte & 7)))
}

/// The codes of a `colr` box, without those that say "unspecified".
fn container_colour(colr: &[u8]) -> ColourTags {
    let code = |at: usize| be16(colr, at).filter(|code| *code != UNSPECIFIED);
    let is_full_range = match colr.get(..4) {
        _ if colr.len() < 10 => return ColourTags::default(),
        Some(b"nclx") => colr.get(10).map(|flags| flags & 0x80 != 0),
        Some(b"nclc") => None,
        _ => return ColourTags::default(),
    };
    ColourTags {
        primaries: code(4),
        transfer: code(6),
        matrix: code(8),
        is_full_range,
    }
}

impl ColourTags {
    /// The container's word goes before the stream's, field by field.
    fn over(self, stream: Self) -> Self {
        let specified = |code: Option<u16>| code.filter(|code| *code != UNSPECIFIED);
        Self {
            primaries: self.primaries.or(specified(stream.primaries)),
            transfer: self.transfer.or(specified(stream.transfer)),
            matrix: self.matrix.or(specified(stream.matrix)),
            is_full_range: self.is_full_range.or(stream.is_full_range),
        }
    }
}

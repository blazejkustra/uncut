//! What a video says about its colours, as the codes of ITU-T H.273.

use uncut_model::MediaColour;

pub const UNSPECIFIED: u16 = 2;

const PRIMARIES: [(&str, u16); 11] = [
    ("bt709", 1),
    ("bt470m", 4),
    ("bt470bg", 5),
    ("smpte170m", 6),
    ("smpte240m", 7),
    ("film", 8),
    ("bt2020", 9),
    ("smpte428", 10),
    ("smpte431", 11),
    ("smpte432", 12),
    ("jedec-p22", 22),
];
const TRANSFERS: [(&str, u16); 16] = [
    ("bt709", 1),
    ("bt470m", 4),
    ("bt470bg", 5),
    ("smpte170m", 6),
    ("smpte240m", 7),
    ("linear", 8),
    ("log100", 9),
    ("log316", 10),
    ("iec61966-2-4", 11),
    ("bt1361e", 12),
    ("iec61966-2-1", 13),
    ("bt2020-10", 14),
    ("bt2020-12", 15),
    ("smpte2084", 16),
    ("smpte428", 17),
    ("arib-std-b67", 18),
];
const MATRICES: [(&str, u16); 13] = [
    ("gbr", 0),
    ("bt709", 1),
    ("fcc", 4),
    ("bt470bg", 5),
    ("smpte170m", 6),
    ("smpte240m", 7),
    ("ycgco", 8),
    ("bt2020nc", 9),
    ("bt2020c", 10),
    ("smpte2085", 11),
    ("chroma-derived-nc", 12),
    ("chroma-derived-c", 13),
    ("ictcp", 14),
];

/// The colours of a frame's pixels. `UNSPECIFIED` codes say that the file doesn't tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour {
    pub primaries: u16,
    pub transfer: u16,
    pub matrix: u16,
    pub is_full_range: bool,
}

impl Default for Colour {
    fn default() -> Self {
        Self {
            primaries: UNSPECIFIED,
            transfer: UNSPECIFIED,
            matrix: UNSPECIFIED,
            is_full_range: false,
        }
    }
}

/// The tone curves of HDR video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hdr {
    Hlg,
    Pq,
}

impl Colour {
    /// Pictures without other tags: RGB with the sRGB curve.
    pub const SRGB: Self = Self {
        primaries: 1,
        transfer: 13,
        matrix: 0,
        is_full_range: true,
    };

    pub fn hdr(&self) -> Option<Hdr> {
        match self.transfer {
            16 => Some(Hdr::Pq),
            18 => Some(Hdr::Hlg),
            _ => None,
        }
    }

    /// The colours ffprobe names. Unknown names count as unspecified.
    pub fn from_names(names: &MediaColour, is_full_range: bool) -> Self {
        Self {
            primaries: code(&PRIMARIES, names.primaries.as_deref()),
            transfer: code(&TRANSFERS, names.transfer.as_deref()),
            matrix: code(&MATRICES, names.matrix.as_deref()),
            is_full_range,
        }
    }
}

pub fn hdr_of(names: &MediaColour) -> Option<Hdr> {
    Colour::from_names(names, false).hdr()
}

fn code(names: &[(&str, u16)], name: Option<&str>) -> u16 {
    let known = names.iter().find(|(known, _)| Some(*known) == name);
    known.map_or(UNSPECIFIED, |(_, code)| *code)
}

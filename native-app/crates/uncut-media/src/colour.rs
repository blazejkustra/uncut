//! What a video says about its colours, as the codes of ITU-T H.273.

use uncut_model::MediaColour;

pub const UNSPECIFIED: u16 = 2;
const BT709: u16 = 1;
const BT601: u16 = 6;
const BT2020: u16 = 9;
/// From this width or this height on, a video without tags counts as HD.
const HD: (u32, u32) = (1280, 720);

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

impl Hdr {
    /// Of its curve, as ffmpeg has it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Hlg => "arib-std-b67",
            Self::Pq => "smpte2084",
        }
    }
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

    pub fn is_untagged(&self) -> bool {
        self.matrix == UNSPECIFIED && self.hdr().is_none()
    }

    /// What turned RGB into the numbers of a video whose stored size is this. One that doesn't
    /// tell is BT.709 in HD and BT.601 below.
    pub fn matrix_at(&self, (width, height): (u32, u32)) -> u16 {
        match (self.matrix, self.hdr()) {
            (UNSPECIFIED, Some(_)) => BT2020,
            (UNSPECIFIED, None) if width >= HD.0 || height >= HD.1 => BT709,
            (UNSPECIFIED, None) => BT601,
            (matrix, _) => matrix,
        }
    }

    /// `matrix_at` for the options of ffmpeg's scaler.
    pub fn scaler_matrix(&self, size: (u32, u32)) -> &'static str {
        match self.matrix_at(size) {
            4 => "fcc",
            5 | BT601 => "bt601",
            7 => "smpte240m",
            BT2020 | 10 => "bt2020",
            _ => "bt709",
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

fn code(names: &[(&str, u16)], name: Option<&str>) -> u16 {
    let known = names.iter().find(|(known, _)| Some(*known) == name);
    known.map_or(UNSPECIFIED, |(_, code)| *code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_without_tags_is_bt709_in_hd_and_bt601_below() {
        let untagged = Colour::default();
        let hd = [
            (1280, 720),
            (1280, 534),
            (960, 720),
            (720, 1280),
            (3840, 2160),
        ];
        for size in hd {
            assert_eq!(untagged.scaler_matrix(size), "bt709", "{size:?}");
        }
        for size in [(640, 360), (720, 576), (1279, 719)] {
            assert_eq!(untagged.scaler_matrix(size), "bt601", "{size:?}");
        }
    }

    #[test]
    fn tags_win_over_the_size() {
        let tagged = |matrix| Colour {
            matrix,
            ..Colour::default()
        };
        assert_eq!(tagged(BT601).scaler_matrix((1920, 1080)), "bt601");
        assert_eq!(tagged(BT709).scaler_matrix((640, 360)), "bt709");
        let hlg = Colour {
            transfer: 18,
            ..Colour::default()
        };
        assert_eq!(hlg.scaler_matrix((640, 360)), "bt2020");
    }
}

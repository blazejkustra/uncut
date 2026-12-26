//! From the numbers in a decoder's planes to encoded RGB, and to the numbers in an encoder's.

use uncut_media::colour::{Hdr, UNSPECIFIED};
use uncut_media::{Colour, Frame, PixelLayout};

const BT709: Luma = Luma(0.2126, 0.0722);
const BT601: Luma = Luma(0.299, 0.114);
/// From this height on, a video without tags counts as HD.
const HD_LINES: u32 = 720;

/// The shares of red and blue in the brightness.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Luma(f64, f64);

/// What happens to the colours after the matrix, for each pixel of the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    /// The numbers count as BT.709, whatever the file's primaries are.
    Keep,
    /// The colours of old television, for small videos without tags.
    SmpteC,
    Hdr(Hdr),
}

/// How a frame's colours are read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reading {
    /// Rows that turn Y, Cb and Cr, as a texture gives them less `zero`, into R, G and B.
    pub rows: [[f32; 4]; 3],
    /// What the texture holds for black, and for no colour in Cb and Cr.
    pub zero: [f32; 4],
    pub tone: Tone,
}

impl Reading {
    pub fn of(frame: &Frame) -> Self {
        Self::new(frame.colour, frame.layout, frame.source_size.1)
    }

    pub fn new(colour: Colour, layout: PixelLayout, lines: u32) -> Self {
        let tone = match colour.hdr() {
            Some(hdr) => Tone::Hdr(hdr),
            None if colour.matrix == UNSPECIFIED && lines < HD_LINES && is_yuv(layout) => {
                Tone::SmpteC
            }
            None => Tone::Keep,
        };
        match Samples::of(layout, colour.is_full_range) {
            Some(samples) => Self {
                rows: rows_to_rgb(luma_of(colour.matrix, tone), samples),
                zero: [samples.black, samples.grey, samples.grey, 0.0].map(|value| value as f32),
                tone,
            },
            None => Self {
                rows: IDENTITY,
                zero: [0.0; 4],
                tone,
            },
        }
    }
}

const IDENTITY: [[f32; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

fn is_yuv(layout: PixelLayout) -> bool {
    !matches!(layout, PixelLayout::Rgba8 | PixelLayout::Rgba16Float)
}

fn luma_of(matrix: u16, tone: Tone) -> Luma {
    match (matrix, tone) {
        (4, _) => Luma(0.30, 0.11),
        (5 | 6, _) | (UNSPECIFIED, Tone::SmpteC) => BT601,
        (7, _) => Luma(0.212, 0.087),
        (9 | 10, _) | (UNSPECIFIED, Tone::Hdr(_)) => Luma(0.2627, 0.0593),
        _ => BT709,
    }
}

/// How numbers from 0 to 1 lie in the values a texture holds, which also go from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Samples {
    /// The value of black, and how far white lies above it.
    black: f64,
    white: f64,
    /// The value of no colour, and how far the strongest one lies on both sides together.
    grey: f64,
    chroma: f64,
}

impl Samples {
    /// None for layouts that hold RGB.
    fn of(layout: PixelLayout, is_full_range: bool) -> Option<Self> {
        // The values of 10-bit samples in textures of 16 bits, in the high or in the low bits.
        let (bits, step) = match layout {
            PixelLayout::Nv12 | PixelLayout::I420 => (8, 1.0 / 255.0),
            PixelLayout::P010 => (10, 64.0 / 65535.0),
            PixelLayout::I420P10 => (10, 1.0 / 65535.0),
            PixelLayout::Rgba8 | PixelLayout::Rgba16Float => return None,
        };
        let unit = step * f64::from(1 << (bits - 8));
        let most = step * f64::from((1 << bits) - 1);
        Some(if is_full_range {
            Self {
                black: 0.0,
                white: most,
                grey: 128.0 * unit,
                chroma: most,
            }
        } else {
            Self {
                black: 16.0 * unit,
                white: 219.0 * unit,
                grey: 128.0 * unit,
                chroma: 224.0 * unit,
            }
        })
    }
}

fn rows_to_rgb(Luma(red, blue): Luma, samples: Samples) -> [[f32; 4]; 3] {
    let green = 1.0 - red - blue;
    let (from_cb, from_cr) = (2.0 * (1.0 - blue), 2.0 * (1.0 - red));
    let rows = [
        [0.0, from_cr],
        [-from_cb * blue / green, -from_cr * red / green],
        [from_cb, 0.0],
    ];
    rows.map(|[cb, cr]| {
        let row = [
            1.0 / samples.white,
            cb / samples.chroma,
            cr / samples.chroma,
            0.0,
        ];
        row.map(|value| value as f32)
    })
}

/// Rows that turn encoded (R, G, B, 1) into what a texture of this layout holds for Y, Cb and Cr, in
/// BT.709 with limited range.
pub(crate) fn rows_to_yuv(layout: PixelLayout) -> Option<[[f32; 4]; 3]> {
    let samples = Samples::of(layout, false)?;
    let Luma(red, blue) = BT709;
    let green = 1.0 - red - blue;
    let (to_cb, to_cr) = (0.5 / (1.0 - blue), 0.5 / (1.0 - red));
    let (white, chroma) = (samples.white, samples.chroma);
    let rows = [
        [red * white, green * white, blue * white, samples.black],
        [
            -red * to_cb * chroma,
            -green * to_cb * chroma,
            (1.0 - blue) * to_cb * chroma,
            samples.grey,
        ],
        [
            (1.0 - red) * to_cr * chroma,
            -green * to_cr * chroma,
            -blue * to_cr * chroma,
            samples.grey,
        ],
    ];
    Some(rows.map(|row| row.map(|value| value as f32)))
}

/// The distance between two numbers in a plane of this layout. 0 where the texture's own steps are
/// the right ones.
pub(crate) fn step_of(layout: PixelLayout) -> f32 {
    match layout {
        PixelLayout::P010 => 64.0 / 65535.0,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: Colour = Colour {
        primaries: 1,
        transfer: 1,
        matrix: 1,
        is_full_range: false,
    };

    fn apply(rows: [[f32; 4]; 3], values: [f64; 3]) -> [f64; 3] {
        rows.map(|row| {
            let products = row.iter().zip(values.iter().chain(&[1.0]));
            products.map(|(a, b)| f64::from(*a) * b).sum()
        })
    }

    fn read(reading: Reading, values: [f64; 3]) -> [f64; 3] {
        let from_zero = [0, 1, 2].map(|index| values[index] - f64::from(reading.zero[index]));
        apply(reading.rows, from_zero)
    }

    fn assert_near(actual: [f64; 3], expected: [f64; 3]) {
        for (actual, expected) in actual.iter().zip(expected) {
            assert!((actual - expected).abs() < 2e-3, "{actual} for {expected}");
        }
    }

    #[test]
    fn white_black_and_red_are_read_in_every_layout() {
        let unit = |layout| match layout {
            PixelLayout::Nv12 | PixelLayout::I420 => 1.0 / 255.0,
            PixelLayout::P010 => 256.0 / 65535.0,
            _ => 4.0 / 65535.0,
        };
        use PixelLayout::{I420, I420P10, Nv12, P010};
        for layout in [Nv12, I420, P010, I420P10] {
            let reading = Reading::new(HD, layout, 1080);
            let at = |codes: [f64; 3]| read(reading, codes.map(|code| code * unit(layout)));
            assert_near(at([235.0, 128.0, 128.0]), [1.0; 3]);
            assert_near(at([16.0, 128.0, 128.0]), [0.0; 3]);
            assert_near(at([62.56, 102.34, 240.0]), [1.0, 0.0, 0.0]);
        }
    }

    #[test]
    fn what_is_written_is_read_back() {
        for layout in [PixelLayout::Nv12, PixelLayout::P010, PixelLayout::I420P10] {
            let written = apply(rows_to_yuv(layout).unwrap(), [0.2, 0.7, 0.4]);
            assert_near(
                read(Reading::new(HD, layout, 1080), written),
                [0.2, 0.7, 0.4],
            );
        }
        assert_eq!(rows_to_yuv(PixelLayout::Rgba8), None);
    }

    #[test]
    fn a_video_without_tags_is_read_by_its_height() {
        let untagged = Colour::default();
        let small = Reading::new(untagged, PixelLayout::Nv12, 576);
        assert_eq!(small.tone, Tone::SmpteC);
        let large = Reading::new(untagged, PixelLayout::Nv12, 720);
        assert_eq!(large, Reading::new(HD, PixelLayout::Nv12, 720));
        let tagged = Colour { matrix: 6, ..HD };
        assert_eq!(
            Reading::new(tagged, PixelLayout::Nv12, 576).tone,
            Tone::Keep
        );
    }
}

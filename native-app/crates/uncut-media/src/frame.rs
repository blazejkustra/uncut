use std::any::Any;
use std::sync::Arc;

use crate::colour::Colour;
use crate::time::MediaTime;

/// How far the stored picture is turned to be shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    None,
    Clockwise90,
    Half,
    Clockwise270,
}

impl Rotation {
    pub fn degrees(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Clockwise90 => 90,
            Self::Half => 180,
            Self::Clockwise270 => 270,
        }
    }

    pub fn from_degrees(degrees: u32) -> Option<Self> {
        match degrees {
            0 => Some(Self::None),
            90 => Some(Self::Clockwise90),
            180 => Some(Self::Half),
            270 => Some(Self::Clockwise270),
            _ => None,
        }
    }

    pub fn swaps_sides(self) -> bool {
        matches!(self, Self::Clockwise90 | Self::Clockwise270)
    }
}

/// How the pixels lie in their planes. 10-bit samples of `P010` fill the high bits of 16, those of
/// `I420P10` the low ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelLayout {
    Nv12,
    P010,
    I420,
    I420P10,
    Rgba8,
    Rgba16Float,
}

impl PixelLayout {
    /// The size in pixels and the bytes per pixel of every plane.
    pub fn planes(self, (width, height): (u32, u32)) -> Vec<PlaneShape> {
        let shape = |width, height, pixel_bytes| PlaneShape {
            width,
            height,
            pixel_bytes,
        };
        let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
        let picture = |bytes| shape(width, height, bytes);
        let chroma = |bytes| shape(half_width, half_height, bytes);
        match self {
            Self::Nv12 => vec![picture(1), chroma(2)],
            Self::P010 => vec![picture(2), chroma(4)],
            Self::I420 => vec![picture(1), chroma(1), chroma(1)],
            Self::I420P10 => vec![picture(2), chroma(2), chroma(2)],
            Self::Rgba8 => vec![picture(4)],
            Self::Rgba16Float => vec![picture(8)],
        }
    }

    pub fn frame_bytes(self, size: (u32, u32)) -> u64 {
        self.planes(size).iter().map(PlaneShape::bytes).sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaneShape {
    pub width: u32,
    pub height: u32,
    pub pixel_bytes: u32,
}

impl PlaneShape {
    pub fn row_bytes(&self) -> usize {
        self.width as usize * self.pixel_bytes as usize
    }

    pub fn bytes(&self) -> u64 {
        self.row_bytes() as u64 * u64::from(self.height)
    }
}

/// What the fourth channel says, where a layout has one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alpha {
    #[default]
    Opaque,
    Straight,
    Premultiplied,
}

/// Rows of pixels, `stride` bytes apart.
#[derive(Clone)]
pub struct Plane {
    pub bytes: Arc<[u8]>,
    pub stride: usize,
}

#[derive(Clone)]
pub enum Pixels {
    Memory(Vec<Plane>),
    /// A picture of the platform's decoder. Only the crate that made it can open it.
    Native(Arc<dyn Any + Send + Sync>),
}

/// One decoded picture. It never changes and is shared by reference.
#[derive(Clone)]
pub struct Frame {
    /// The time in the media at which the picture appears, and at which the next one takes over.
    pub start: MediaTime,
    pub end: MediaTime,
    /// The size of plane 0, which may be smaller than the source.
    pub size: (u32, u32),
    pub source_size: (u32, u32),
    /// The turn the picture still needs to be shown.
    pub rotation: Rotation,
    pub layout: PixelLayout,
    pub colour: Colour,
    /// The brightest light, in nits, of the display the film was made on, when the file tells.
    pub mastering_peak: Option<f32>,
    pub alpha: Alpha,
    pub pixels: Pixels,
}

impl Frame {
    pub fn bytes(&self) -> u64 {
        self.layout.frame_bytes(self.size)
    }
}

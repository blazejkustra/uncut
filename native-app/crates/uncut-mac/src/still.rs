//! Still images through ImageIO, which reads HEIC and colour profiles.

use std::ptr;
use std::sync::Arc;

use objc2_core_foundation::{CFData, CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    CGInterpolationQuality, kCGColorSpaceSRGB,
};
use objc2_image_io::CGImageSource;
use uncut_media::{
    Alpha, Frame, FrameReader, MediaError, MediaFile, MediaTime, PixelLayout, Pixels, Plane, Read,
};

const MOST_BYTES: u64 = 512 * 1024 * 1024;

/// One picture that lasts for ever.
pub(crate) struct StillReader {
    file: Arc<MediaFile>,
    size: Option<(u32, u32)>,
    is_over: bool,
}

impl StillReader {
    pub fn check(file: &MediaFile) -> Result<(), MediaError> {
        let probe = file.probe();
        // A flip can't be told apart from a turn by a `Rotation`. ffmpeg makes it.
        if probe.mirrored || probe.container == "svg" {
            return Err(MediaError::Unsupported("not a plain picture".into()));
        }
        Ok(())
    }

    pub fn new(file: &Arc<MediaFile>) -> Result<Self, MediaError> {
        Self::check(file)?;
        Ok(Self {
            file: Arc::clone(file),
            size: None,
            is_over: false,
        })
    }

    fn draw(&self) -> Result<Frame, MediaError> {
        let info = super::decode::info_of(&self.file)?;
        let bytes = self.file.bytes();
        if bytes.len() > MOST_BYTES {
            return Err(MediaError::Unreadable("the picture is too large".into()));
        }
        let data = CFData::from_bytes(&bytes.read_range(0, bytes.len() as usize)?);
        let image = first_image(&data)
            .ok_or_else(|| MediaError::Unsupported("macOS can't read this picture".into()))?;
        let is_opaque = is_opaque(&image);
        let source_size = (
            CGImage::width(Some(&image)) as u32,
            CGImage::height(Some(&image)) as u32,
        );
        let size = self.size.unwrap_or(source_size);
        Ok(Frame {
            start: MediaTime::ZERO,
            end: MediaTime::FOREVER,
            size,
            source_size,
            rotation: info.rotation,
            layout: PixelLayout::Rgba8,
            colour: info.colour,
            mastering_peak: None,
            alpha: if is_opaque {
                Alpha::Opaque
            } else {
                Alpha::Premultiplied
            },
            pixels: Pixels::Memory(vec![pixels(&image, size)?]),
        })
    }
}

impl FrameReader for StillReader {
    fn start_at(&mut self, _: MediaTime) -> Result<(), MediaError> {
        self.is_over = false;
        Ok(())
    }

    fn next(&mut self, _: &dyn Fn() -> bool) -> Result<Read, MediaError> {
        if self.is_over {
            return Ok(Read::End);
        }
        self.is_over = true;
        Ok(Read::Frame(self.draw()?))
    }

    fn set_size(&mut self, size: Option<(u32, u32)>) {
        self.size = size;
    }
}

fn first_image(data: &CFData) -> Option<CFRetained<CGImage>> {
    // SAFETY: the data is alive for both calls, and no options are given.
    unsafe {
        let source = CGImageSource::with_data(data, None)?;
        source.image_at_index(source.primary_image_index(), None)
    }
}

fn is_opaque(image: &CGImage) -> bool {
    matches!(
        CGImage::alpha_info(Some(image)),
        CGImageAlphaInfo::None | CGImageAlphaInfo::NoneSkipFirst | CGImageAlphaInfo::NoneSkipLast
    )
}

/// The picture in sRGB, drawn into memory of our own.
pub(crate) fn pixels(image: &CGImage, (width, height): (u32, u32)) -> Result<Plane, MediaError> {
    let stride = width as usize * 4;
    let mut bytes = vec![0_u8; stride * height as usize];
    let refused = || MediaError::Unreadable("the picture can't be drawn".into());
    // SAFETY: `kCGColorSpaceSRGB` is a constant.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).ok_or_else(refused)?;
    // SAFETY: the memory holds `height` rows of `stride` bytes and outlives the context, which is
    // dropped before `bytes` is used again.
    let context = unsafe {
        CGBitmapContextCreate(
            ptr::from_mut(&mut bytes[..]).cast(),
            width as usize,
            height as usize,
            8,
            stride,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }
    .ok_or_else(refused)?;
    let whole = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize {
            width: width.into(),
            height: height.into(),
        },
    };
    CGContext::set_interpolation_quality(Some(&context), CGInterpolationQuality::High);
    CGContext::draw_image(Some(&context), whole, Some(image));
    drop(context);
    Ok(Plane {
        bytes: bytes.into(),
        stride,
    })
}

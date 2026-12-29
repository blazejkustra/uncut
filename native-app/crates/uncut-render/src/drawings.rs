//! SVG files as decoded pictures, for whoever asks a decoder for one. The canvas doesn't: it draws
//! them again at every size.

use std::sync::Arc;

use uncut_media::{
    Alpha, Colour, Decoders, Frame, FrameReader, FrameSource, Lane, LaneOptions, LanePool,
    MediaError, MediaFile, MediaTime, OpenReader, PixelLayout, Pixels, Plane, Read, Rotation,
    SourceInfo, fitted, one_picture,
};
use uncut_scene::{Drawing, Fonts};

use crate::painter::rasterised;

pub fn drawing_decoders(fonts: Arc<Fonts>) -> Arc<dyn Decoders> {
    Arc::new(DrawingDecoders { fonts })
}

struct DrawingDecoders {
    fonts: Arc<Fonts>,
}

impl DrawingDecoders {
    fn info<'a>(&self, file: &'a MediaFile) -> Result<&'a SourceInfo, MediaError> {
        let info = file.info().filter(|_| file.probe().container == "svg");
        info.ok_or_else(|| MediaError::Unsupported("it isn't a drawing".to_owned()))
    }
}

impl Decoders for DrawingDecoders {
    fn open(
        &self,
        file: &Arc<MediaFile>,
        options: LaneOptions,
    ) -> Result<Box<dyn FrameSource>, MediaError> {
        let info = self.info(file)?.clone();
        let frame_bytes = PixelLayout::Rgba8.frame_bytes(info.size);
        let (file, fonts) = (Arc::clone(file), Arc::clone(&self.fonts));
        let open: OpenReader =
            Box::new(move || Ok(Box::new(DrawingReader::new(&file, &fonts)?) as Box<_>));
        let lane = Lane::new(info, frame_bytes, 0, options, &LanePool::shared(), open)?;
        Ok(Box::new(lane))
    }

    fn picture(
        &self,
        file: &Arc<MediaFile>,
        at: MediaTime,
        size: Option<(u32, u32)>,
    ) -> Result<Arc<Frame>, MediaError> {
        let size = fitted(self.info(file)?.size, size);
        one_picture(&mut DrawingReader::new(file, &self.fonts)?, at, size)
    }
}

/// One picture that lasts for ever.
struct DrawingReader {
    drawing: Drawing,
    source_size: (u32, u32),
    size: Option<(u32, u32)>,
    is_over: bool,
}

impl DrawingReader {
    fn new(file: &MediaFile, fonts: &Fonts) -> Result<Self, MediaError> {
        let info = file.info();
        let info = info.ok_or_else(|| MediaError::Unsupported("it has no picture".to_owned()))?;
        let bytes = file.bytes();
        let markup = bytes.read_range(0, bytes.len() as usize)?;
        let markup = String::from_utf8_lossy(&markup);
        Ok(Self {
            drawing: Drawing::read(&markup, fonts).map_err(MediaError::Unreadable)?,
            source_size: info.size,
            size: None,
            is_over: false,
        })
    }

    fn draw(&self) -> Result<Frame, MediaError> {
        let size = self.size.unwrap_or(self.source_size);
        let pixels = rasterised(&self.drawing, size)
            .ok_or_else(|| MediaError::Unreadable("the drawing has no size".to_owned()))?;
        Ok(Frame {
            start: MediaTime::ZERO,
            end: MediaTime::FOREVER,
            size,
            source_size: self.source_size,
            rotation: Rotation::None,
            layout: PixelLayout::Rgba8,
            colour: Colour::SRGB,
            mastering_peak: None,
            alpha: Alpha::Premultiplied,
            pixels: Pixels::Memory(vec![Plane {
                bytes: pixels.data().into(),
                stride: size.0 as usize * 4,
            }]),
        })
    }
}

impl FrameReader for DrawingReader {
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

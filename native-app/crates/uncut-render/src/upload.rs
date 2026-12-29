//! Frames in memory, copied into textures.

use std::sync::Arc;

use smallvec::SmallVec;
use uncut_media::{Frame, PixelLayout, Pixels, Plane, PlaneShape};
use wgpu::{TextureFormat, TextureUsages};

use crate::textures::{Sheet, extent};
use crate::{Gpu, PlaneImporter, Planes, RenderError};

struct UploadImporter;

/// For frames that lie in memory.
pub fn upload_importer() -> Box<dyn PlaneImporter> {
    Box::new(UploadImporter)
}

impl PlaneImporter for UploadImporter {
    fn import(&mut self, gpu: &Gpu, frame: &Arc<Frame>) -> Result<Planes, RenderError> {
        let Pixels::Memory(planes) = &frame.pixels else {
            let message = "a frame of the system's decoder isn't in memory";
            return Err(RenderError::Unsupported(message.to_owned()));
        };
        let shapes = frame.layout.planes(frame.size);
        let formats = plane_formats(frame.layout);
        let mut views = SmallVec::new();
        for ((plane, shape), format) in planes.iter().zip(&shapes).zip(formats) {
            views.push(upload(gpu, plane, shape, *format)?);
        }
        Ok(Planes {
            layout: frame.layout,
            size: frame.size,
            views,
            keep: None,
        })
    }

    fn flush(&mut self, _: &Gpu) {}
}

/// The textures that hold a layout's planes.
pub fn plane_formats(layout: PixelLayout) -> &'static [TextureFormat] {
    use TextureFormat::{R8Unorm, R16Unorm, Rg8Unorm, Rg16Unorm, Rgba8Unorm, Rgba16Float};
    match layout {
        PixelLayout::Nv12 => &[R8Unorm, Rg8Unorm],
        PixelLayout::P010 => &[R16Unorm, Rg16Unorm],
        PixelLayout::I420 => &[R8Unorm; 3],
        PixelLayout::I420P10 => &[R16Unorm; 3],
        PixelLayout::Rgba8 => &[Rgba8Unorm],
        PixelLayout::Rgba16Float => &[Rgba16Float],
    }
}

fn upload(
    gpu: &Gpu,
    plane: &Plane,
    shape: &PlaneShape,
    format: TextureFormat,
) -> Result<wgpu::TextureView, RenderError> {
    let size = (shape.width, shape.height);
    let needed = plane.stride * (shape.height as usize - 1) + shape.row_bytes();
    if plane.stride < shape.row_bytes() || plane.bytes.len() < needed {
        let message = format!("a plane of {size:?} has {} bytes", plane.bytes.len());
        return Err(RenderError::Unsupported(message));
    }
    let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    let sheet = Sheet::new(&gpu.device, size, format, usage);
    gpu.queue.write_texture(
        sheet.texture.as_image_copy(),
        &plane.bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(plane.stride as u32),
            rows_per_image: None,
        },
        extent(size),
    );
    Ok(sheet.view)
}

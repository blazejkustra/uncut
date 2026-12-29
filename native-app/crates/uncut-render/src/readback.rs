//! Pictures from the GPU into memory.

use std::collections::VecDeque;
use std::sync::Arc;

use smallvec::SmallVec;
use uncut_media::{Alpha, Colour, Frame, MediaTime, PixelLayout, Pixels, Plane, Rotation};
use wgpu::{
    Buffer, BufferUsages, CommandEncoder, Device, MapMode, SubmissionIndex, Texture, TextureUsages,
};

use crate::textures::{Sheet, extent};
use crate::upload::plane_formats;
use crate::{Gpu, OutputPool, Planes, RenderError};

/// Pictures that may be on their way at once.
const PICTURES: usize = 3;

/// BT.709 with limited range, which is what the compositor writes into YUV planes.
const ENCODED: Colour = Colour {
    primaries: 1,
    transfer: 1,
    matrix: 1,
    is_full_range: false,
};

/// A buffer that takes the pixels of one texture.
pub(crate) struct Readback {
    buffer: Buffer,
    size: (u32, u32),
    row_bytes: u32,
}

impl Readback {
    pub fn new(device: &Device, size: (u32, u32), pixel_bytes: u32) -> Self {
        let row_bytes = size.0 * pixel_bytes;
        let stride = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(stride) * u64::from(size.1),
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            size,
            row_bytes,
        }
    }

    fn stride(&self) -> u32 {
        self.row_bytes
            .next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
    }

    pub fn copy(&self, encoder: &mut CommandEncoder, texture: &Texture) {
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.stride()),
                    rows_per_image: None,
                },
            },
            extent(self.size),
        );
    }

    /// The rows without padding, once that submission is done.
    pub fn wait(&self, gpu: &Gpu, drawn: SubmissionIndex) -> Result<Vec<u8>, RenderError> {
        let slice = self.buffer.slice(..);
        slice.map_async(MapMode::Read, |_| {});
        gpu.wait(Some(drawn))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|_| RenderError::DeviceLost)?;
        let rows = mapped.chunks_exact(self.stride() as usize);
        let bytes = rows.flat_map(|row| &row[..self.row_bytes as usize]);
        let bytes = bytes.copied().collect();
        drop(mapped);
        self.buffer.unmap();
        Ok(bytes)
    }
}

struct Slot {
    sheets: Vec<Sheet>,
    readbacks: Vec<Readback>,
}

struct ReadbackPool {
    size: (u32, u32),
    layout: PixelLayout,
    free: Vec<Slot>,
    drawn: VecDeque<Slot>,
}

/// Planes that are copied into memory when they are drawn.
pub fn readback_pool(
    gpu: &Gpu,
    size: (u32, u32),
    layout: PixelLayout,
) -> Result<Box<dyn OutputPool>, RenderError> {
    let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
    let slot = |_| {
        let shapes = layout.planes(size);
        let sheets = shapes.iter().zip(plane_formats(layout));
        Slot {
            sheets: sheets
                .map(|(shape, format)| {
                    Sheet::new(&gpu.device, (shape.width, shape.height), *format, usage)
                })
                .collect(),
            readbacks: shapes
                .iter()
                .map(|shape| {
                    let size = (shape.width, shape.height);
                    Readback::new(&gpu.device, size, shape.pixel_bytes)
                })
                .collect(),
        }
    };
    Ok(Box::new(ReadbackPool {
        size,
        layout,
        free: (0..PICTURES).map(slot).collect(),
        drawn: VecDeque::new(),
    }))
}

impl OutputPool for ReadbackPool {
    fn acquire(&mut self, _: &Gpu) -> Result<Planes, RenderError> {
        let slot = self.free.pop().ok_or_else(|| {
            RenderError::Unsupported(format!("more than {PICTURES} pictures at once"))
        })?;
        let views: SmallVec<_> = slot.sheets.iter().map(|sheet| sheet.view.clone()).collect();
        self.drawn.push_back(slot);
        Ok(Planes {
            layout: self.layout,
            size: self.size,
            views,
            keep: None,
        })
    }

    fn finish(
        &mut self,
        gpu: &Gpu,
        _: Planes,
        _: SubmissionIndex,
    ) -> Result<Arc<Frame>, RenderError> {
        let missing = || RenderError::Unsupported("no picture was asked for".to_owned());
        let slot = self.drawn.pop_front().ok_or_else(missing)?;
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        for (sheet, readback) in slot.sheets.iter().zip(&slot.readbacks) {
            readback.copy(&mut encoder, &sheet.texture);
        }
        let copied = gpu.queue.submit([encoder.finish()]);
        let planes = slot.readbacks.iter().map(|readback| {
            Ok(Plane {
                bytes: readback.wait(gpu, copied.clone())?.into(),
                stride: readback.row_bytes as usize,
            })
        });
        let planes = planes.collect::<Result<Vec<_>, RenderError>>()?;
        self.free.push(slot);
        Ok(Arc::new(self.frame(planes)))
    }
}

impl ReadbackPool {
    fn frame(&self, planes: Vec<Plane>) -> Frame {
        let is_rgb = matches!(self.layout, PixelLayout::Rgba8 | PixelLayout::Rgba16Float);
        Frame {
            start: MediaTime::ZERO,
            end: MediaTime::ZERO,
            size: self.size,
            source_size: self.size,
            rotation: Rotation::None,
            layout: self.layout,
            colour: if is_rgb { Colour::SRGB } else { ENCODED },
            mastering_peak: None,
            alpha: if is_rgb {
                Alpha::Straight
            } else {
                Alpha::Opaque
            },
            pixels: Pixels::Memory(planes),
        }
    }
}

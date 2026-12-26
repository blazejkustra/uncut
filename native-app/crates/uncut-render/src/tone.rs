//! The tables that turn HDR colours into SDR ones, made by `cargo xtask tone`.

use half::f16;
use uncut_media::colour::Hdr;
use wgpu::TextureView;

use crate::Gpu;
use crate::passes::volume;

/// Points along each side, and the bytes of a point in the file.
const SIDE: u32 = 65;
const POINT_BYTES: usize = 6;
const HLG: &[u8] = include_bytes!("../../../assets/tone/hlg.rgb16");
const PQ: &[u8] = include_bytes!("../../../assets/tone/pq.rgb16");

const _: () = assert!(HLG.len() == (SIDE * SIDE * SIDE) as usize * POINT_BYTES);
const _: () = assert!(PQ.len() == HLG.len());

/// Uploaded when the first HDR picture comes.
#[derive(Default)]
pub(crate) struct Tables {
    hlg: Option<TextureView>,
    pq: Option<TextureView>,
}

impl Tables {
    pub fn of(&mut self, gpu: &Gpu, hdr: Hdr) -> TextureView {
        let (table, points) = match hdr {
            Hdr::Hlg => (&mut self.hlg, HLG),
            Hdr::Pq => (&mut self.pq, PQ),
        };
        table.get_or_insert_with(|| upload(gpu, points)).clone()
    }
}

fn upload(gpu: &Gpu, points: &[u8]) -> TextureView {
    let one = f16::ONE.to_le_bytes();
    let mut texels = Vec::with_capacity(points.len() / POINT_BYTES * 8);
    for point in points.as_chunks::<POINT_BYTES>().0 {
        for channel in point.as_chunks().0 {
            let level = u16::from_le_bytes(*channel);
            let share = f32::from(level) / f32::from(u16::MAX);
            texels.extend(f16::from_f32(share).to_le_bytes());
        }
        texels.extend(one);
    }
    let (texture, view) = volume(&gpu.device, SIDE);
    gpu.queue.write_texture(
        texture.as_image_copy(),
        &texels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SIDE * 8),
            rows_per_image: Some(SIDE),
        },
        texture.size(),
    );
    view
}

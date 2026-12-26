//! The colour tables of clips as textures.

use std::sync::Arc;

use half::f16;
use uncut_core::effects::ColourTable;
use wgpu::TextureView;

use crate::Gpu;
use crate::passes::volume;

/// After so many pictures without use a table is let go of.
const PATIENCE: u64 = 30;

#[derive(Default)]
pub(crate) struct Grades {
    tables: Vec<Grade>,
    pictures: u64,
}

struct Grade {
    /// Keeps its address from being used for another one.
    table: Arc<ColourTable>,
    view: TextureView,
    used: u64,
}

impl Grades {
    pub fn begin(&mut self) {
        self.pictures += 1;
        let oldest = self.pictures.saturating_sub(PATIENCE);
        self.tables.retain(|grade| grade.used >= oldest);
    }

    pub fn of(&mut self, gpu: &Gpu, table: &Arc<ColourTable>) -> TextureView {
        let mut tables = self.tables.iter_mut();
        if let Some(known) = tables.find(|grade| Arc::ptr_eq(&grade.table, table)) {
            known.used = self.pictures;
            return known.view.clone();
        }
        let view = upload(gpu, table);
        self.tables.push(Grade {
            table: Arc::clone(table),
            view: view.clone(),
            used: self.pictures,
        });
        view
    }

    pub fn clear(&mut self) {
        self.tables.clear();
    }
}

fn upload(gpu: &Gpu, table: &ColourTable) -> TextureView {
    let texels: Vec<u8> = table
        .rgb
        .iter()
        .flat_map(|[red, green, blue]| [*red, *green, *blue, 1.0])
        .flat_map(|value| f16::from_f32(value).to_le_bytes())
        .collect();
    let side = table.size as u32;
    let (texture, view) = volume(&gpu.device, side);
    gpu.queue.write_texture(
        texture.as_image_copy(),
        &texels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(side * 8),
            rows_per_image: Some(side),
        },
        texture.size(),
    );
    view
}

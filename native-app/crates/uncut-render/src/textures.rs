//! Textures that one picture needs while it is drawn, kept for the next one.

use std::collections::HashMap;

use wgpu::{Device, Extent3d, Texture, TextureFormat, TextureUsages, TextureView};

/// Encoded values, premultiplied. Every picture is put together in it.
pub(crate) const WORKING: TextureFormat = TextureFormat::Rgba16Float;
/// Sizes grow in steps, so that a picture that slowly grows doesn't need a new texture each time.
const STEP: u32 = 64;
/// After so many pictures without use a texture is given back.
const PATIENCE: u64 = 30;

#[derive(Clone, Debug)]
pub(crate) struct Sheet {
    pub texture: Texture,
    pub view: TextureView,
    pub size: (u32, u32),
}

impl Sheet {
    pub fn new(
        device: &Device,
        size: (u32, u32),
        format: TextureFormat,
        usage: TextureUsages,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            size,
        }
    }
}

pub(crate) fn extent((width, height): (u32, u32)) -> Extent3d {
    Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

pub(crate) fn stepped(length: u32) -> u32 {
    length.max(1).next_multiple_of(STEP)
}

/// Lends working textures. All of them come back when the next picture begins.
#[derive(Default)]
pub(crate) struct Textures {
    free: HashMap<(u32, u32), Vec<(u64, Sheet)>>,
    lent: Vec<Sheet>,
    pictures: u64,
}

impl Textures {
    pub fn begin(&mut self) {
        self.pictures += 1;
        for sheet in self.lent.drain(..) {
            let same = self.free.entry(sheet.size).or_default();
            same.push((self.pictures, sheet));
        }
        let oldest = self.pictures.saturating_sub(PATIENCE);
        self.free.retain(|_, sheets| {
            sheets.retain(|(used, _)| *used >= oldest);
            !sheets.is_empty()
        });
    }

    /// Its pixels are whatever was drawn before.
    pub fn lend(&mut self, device: &Device, size: (u32, u32)) -> Sheet {
        let kept = self.free.get_mut(&size).and_then(Vec::pop);
        let sheet = kept.map_or_else(|| working_sheet(device, size), |(_, sheet)| sheet);
        self.lent.push(sheet.clone());
        sheet
    }

    /// Keeps a lent texture out of the round, for as long as the caller holds it.
    pub fn keep(&mut self, sheet: &Sheet) {
        self.lent.retain(|lent| lent.texture != sheet.texture);
    }

    pub fn give_back(&mut self, sheet: Sheet) {
        self.lent.push(sheet);
    }

    pub fn clear(&mut self) {
        self.free.clear();
        self.lent.clear();
    }
}

fn working_sheet(device: &Device, size: (u32, u32)) -> Sheet {
    let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
    Sheet::new(device, size, WORKING, usage)
}

//! Pictures as PNG files.

use std::path::Path;

use anyhow::{Context, Result};
use image::{ExtendedColorType, ImageFormat};
use uncut_render::Picture;

use crate::compare::Area;

const GAP: usize = 8;
/// How much a difference is raised to be seen.
const RAISED: u16 = 8;

pub fn read(path: &Path) -> Result<Picture> {
    let reading = || format!("reading {}", path.display());
    let bytes = std::fs::read(path).with_context(reading)?;
    let picture = image::load_from_memory_with_format(&bytes, ImageFormat::Png);
    let picture = picture.with_context(reading)?.into_rgba8();
    Ok(Picture {
        size: picture.dimensions(),
        rgba: picture.into_raw(),
    })
}

pub fn write(picture: &Picture, path: &Path) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let (width, height) = picture.size;
    let colour = ExtendedColorType::Rgba8;
    image::save_buffer_with_format(path, &picture.rgba, width, height, colour, ImageFormat::Png)
        .with_context(|| format!("writing {}", path.display()))
}

/// An area of the reference, of the own picture and of their raised difference.
pub fn side_by_side(expected: &Picture, actual: &Picture, area: Area) -> Picture {
    let is_wide = area.width() > area.height();
    let (across, down) = if is_wide { (0, 1) } else { (1, 0) };
    let (width, height) = (area.width(), area.height());
    let step = (across * (width + GAP), down * (height + GAP));
    let size = (width + 2 * step.0, height + 2 * step.1);
    let mut rgba = vec![255; size.0 * size.1 * 4];
    for y in 0..height {
        for x in 0..width {
            let from = ((area.0[1] + y) * expected.size.0 as usize + area.0[0] + x) * 4;
            let (a, b) = (&expected.rgba[from..][..3], &actual.rgba[from..][..3]);
            let gap = [0, 1, 2].map(|colour| raised(a[colour], b[colour]));
            for (index, colours) in [a, b, &gap].into_iter().enumerate() {
                let to = ((y + index * step.1) * size.0 + x + index * step.0) * 4;
                rgba[to..to + 3].copy_from_slice(colours);
            }
        }
    }
    Picture {
        size: (size.0 as u32, size.1 as u32),
        rgba,
    }
}

fn raised(a: u8, b: u8) -> u8 {
    (u16::from(a.abs_diff(b)) * RAISED).min(255) as u8
}

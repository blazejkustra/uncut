//! A shader effect on a sample picture: a sky, a sun, hills, sea and patches of colour.

use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use tempfile::TempDir;
use uncut_agent::hosts::Picture as Encoded;
use uncut_core::Timeline;
use uncut_core::plan::agent::ShaderDef;
use uncut_model::shader::SHADER_EFFECT;
use uncut_model::{MediaKind, ModuleUse};
use uncut_render::Picture;

use super::Bench;
use super::one_clip::{file_as_media, with_effects};
use super::pictures::png;

const SIZE: (u32, u32) = (480, 270);
const RATE: f64 = 30.0;
/// Half a second in.
const MOMENT: f64 = 15.0;
const PATCHES: [[f64; 3]; 6] = [
    [230.0, 57.0, 70.0],
    [244.0, 211.0, 94.0],
    [42.0, 157.0, 143.0],
    [91.0, 75.0, 219.0],
    [255.0; 3],
    [17.0; 3],
];

pub fn try_on_a_picture(bench: &mut Bench, shader: &ShaderDef) -> Result<Encoded, String> {
    let folder = TempDir::new().map_err(|error| error.to_string())?;
    let file = folder.path().join("sample.png");
    write_sample(&file)?;
    let params = json!({
        "shader": shader.id,
        "name": shader.name,
        "fields": shader.params,
        "wgsl": shader.wgsl,
        "values": {},
    });
    let mut effect = ModuleUse::new(SHADER_EFFECT.to_owned());
    effect.params = params.as_object().cloned();
    let media = file_as_media(&file, MediaKind::Image);
    let edit = with_effects(folder.path(), media, SIZE, RATE, vec![effect]);
    let timeline = Arc::new(Timeline::new(&edit.project));
    png(&bench.grab(&edit, &timeline, MOMENT, SIZE)?)
}

fn write_sample(file: &Path) -> Result<(), String> {
    let (width, height) = SIZE;
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let rgba = pixels.flat_map(|(x, y)| {
        let across = f64::from(x) / f64::from(width);
        let down = f64::from(y) / f64::from(height);
        let [r, g, b] = sample_at(across, down).map(|channel| channel as u8);
        [r, g, b, 255]
    });
    let sample = png(&Picture {
        size: SIZE,
        rgba: rgba.collect(),
    })?;
    std::fs::write(file, sample.bytes).map_err(|error| error.to_string())
}

fn sample_at(across: f64, down: f64) -> [f64; 3] {
    if down > 0.82 && down < 0.94 && across > 0.4 {
        let patch = ((across - 0.4) / 0.1) as usize;
        return PATCHES[patch.min(PATCHES.len() - 1)];
    }
    if down > 0.72 {
        return [
            30.0 + 30.0 * (1.0 - down),
            90.0 - 40.0 * down,
            120.0 - 50.0 * down,
        ];
    }
    if down > 0.62 + 0.06 * (across * 9.0).sin() {
        return [59.0, 93.0, 58.0];
    }
    if (across - 0.65).hypot(down - 0.45) < 0.08 {
        return [255.0, 244.0, 196.0];
    }
    [
        60.0 + 180.0 * down,
        110.0 + 80.0 * down,
        190.0 - 100.0 * down,
    ]
}

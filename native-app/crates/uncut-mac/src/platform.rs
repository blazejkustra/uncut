use std::sync::Arc;

use uncut_engine::{EngineError, Platform};
use uncut_media::tools::Tools;
use uncut_media::{PixelLayout, pipe_decoders, pipe_encoders};
use uncut_render::{Gpu, OutputPool, RenderError, drawing_decoders, readback_pool};
use uncut_scene::Fonts;

use crate::decode::mac_decoders;
use crate::encode::mac_encoders;
use crate::import::native_importer;
use crate::output::surface_pool;
use crate::sound::SystemOutput;

/// VideoToolbox first and ffmpeg pipes second, zero-copy import and output, CoreAudio.
pub fn platform(tools: Tools) -> Result<Platform, EngineError> {
    let gpu = Gpu::new()?;
    let (importer_gpu, output_gpu) = (Arc::clone(&gpu), Arc::clone(&gpu));
    Ok(Platform {
        decoders: vec![
            mac_decoders(),
            drawing_decoders(Fonts::load(&[])),
            pipe_decoders(&tools),
        ],
        encoders: vec![mac_encoders(), pipe_encoders(&tools)],
        importer: Arc::new(move || native_importer(&importer_gpu)),
        output: Arc::new(move |size, layout| output(&output_gpu, size, layout)),
        sound: Some(Arc::new(|| Ok(Box::new(SystemOutput::default())))),
        tools,
        gpu,
    })
}

/// Planes for VideoToolbox stay where the GPU has them. Those for ffmpeg have to be in memory.
fn output(
    gpu: &Gpu,
    size: (u32, u32),
    layout: PixelLayout,
) -> Result<Box<dyn OutputPool>, RenderError> {
    match layout {
        PixelLayout::Nv12 | PixelLayout::P010 => surface_pool(gpu, size, layout),
        _ => readback_pool(gpu, size, layout),
    }
}

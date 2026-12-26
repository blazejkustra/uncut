use std::sync::Arc;

use uncut_engine::{EngineError, Platform};
use uncut_media::pipe_decoders;
use uncut_media::tools::Tools;
use uncut_render::{Gpu, drawing_decoders};
use uncut_scene::Fonts;

use crate::decode::mac_decoders;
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
        encoders: Vec::new(),
        importer: Arc::new(move || native_importer(&importer_gpu)),
        output: Arc::new(move |size, layout| surface_pool(&output_gpu, size, layout)),
        sound: Some(Arc::new(|| Ok(Box::new(SystemOutput::default())))),
        tools,
        gpu,
    })
}

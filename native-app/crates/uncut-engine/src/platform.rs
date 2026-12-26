use std::sync::Arc;

use uncut_audio::MakeDevice;
use uncut_media::tools::Tools;
use uncut_media::{Decoders, Encoders, PixelLayout, pipe_decoders, pipe_encoders};
use uncut_render::{
    Gpu, OutputPool, PlaneImporter, RenderError, drawing_decoders, readback_pool, upload_importer,
};
use uncut_scene::Fonts;

use crate::EngineError;

pub type MakeImporter = Arc<dyn Fn() -> Result<Box<dyn PlaneImporter>, RenderError> + Send + Sync>;
pub type MakeOutput =
    Arc<dyn Fn((u32, u32), PixelLayout) -> Result<Box<dyn OutputPool>, RenderError> + Send + Sync>;

/// The only place where a system's parts come in.
#[derive(Clone)]
pub struct Platform {
    pub tools: Tools,
    pub gpu: Arc<Gpu>,
    /// Asked in order.
    pub decoders: Vec<Arc<dyn Decoders>>,
    pub encoders: Vec<Arc<dyn Encoders>>,
    pub importer: MakeImporter,
    pub output: MakeOutput,
    /// `None` on a server.
    pub sound: Option<MakeDevice>,
}

impl Platform {
    /// ffmpeg pipes, uploads, readback, no sound device.
    pub fn portable(tools: Tools) -> Result<Self, EngineError> {
        let gpu = Gpu::new()?;
        let output_gpu = Arc::clone(&gpu);
        Ok(Self {
            decoders: vec![drawing_decoders(Fonts::load(&[])), pipe_decoders(&tools)],
            encoders: vec![pipe_encoders(&tools)],
            importer: Arc::new(|| Ok(upload_importer())),
            output: Arc::new(move |size, layout| readback_pool(&output_gpu, size, layout)),
            sound: None,
            tools,
            gpu,
        })
    }
}

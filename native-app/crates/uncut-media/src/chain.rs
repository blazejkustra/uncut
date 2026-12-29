use std::sync::Arc;

use crate::{Decoders, Frame, FrameSource, LaneOptions, MediaError, MediaFile, MediaTime};

/// Decoders that are asked one after another. What one doesn't support goes to the next.
pub fn first_able(decoders: Vec<Arc<dyn Decoders>>) -> Arc<dyn Decoders> {
    Arc::new(Chain(decoders))
}

struct Chain(Vec<Arc<dyn Decoders>>);

impl Chain {
    fn ask<T>(
        &self,
        ask: impl Fn(&dyn Decoders) -> Result<T, MediaError>,
    ) -> Result<T, MediaError> {
        let mut refused = MediaError::unsupported("there is no decoder for it");
        for decoders in &self.0 {
            match ask(decoders.as_ref()) {
                Err(error @ MediaError::Unsupported(_)) => refused = error,
                answer => return answer,
            }
        }
        Err(refused)
    }
}

impl Decoders for Chain {
    fn open(
        &self,
        file: &Arc<MediaFile>,
        options: LaneOptions,
    ) -> Result<Box<dyn FrameSource>, MediaError> {
        self.ask(|decoders| decoders.open(file, options.clone()))
    }

    fn picture(
        &self,
        file: &Arc<MediaFile>,
        at: MediaTime,
        size: Option<(u32, u32)>,
    ) -> Result<Arc<Frame>, MediaError> {
        self.ask(|decoders| decoders.picture(file, at, size))
    }
}

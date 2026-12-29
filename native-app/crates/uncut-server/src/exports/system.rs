//! What this system draws, reads and encodes with.

use std::sync::Arc;

use uncut_engine::{EngineError, Platform};
use uncut_media::tools::Tools;
use uncut_media::{Encoders, pipe_encoders};

pub(super) fn platform() -> Result<Platform, EngineError> {
    platform_with(Tools::from_environment())
}

#[cfg(target_os = "macos")]
pub(crate) fn platform_with(tools: Tools) -> Result<Platform, EngineError> {
    uncut_mac::platform(tools)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn platform_with(tools: Tools) -> Result<Platform, EngineError> {
    Platform::portable(tools)
}

/// Those of the platform, without a GPU.
#[cfg(target_os = "macos")]
pub(super) fn encoders(tools: &Tools) -> Vec<Arc<dyn Encoders>> {
    vec![uncut_mac::encode::mac_encoders(), pipe_encoders(tools)]
}

#[cfg(not(target_os = "macos"))]
pub(super) fn encoders(tools: &Tools) -> Vec<Arc<dyn Encoders>> {
    vec![pipe_encoders(tools)]
}

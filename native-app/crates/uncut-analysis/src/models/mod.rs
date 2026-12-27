//! The speech models: which there are, which are on this computer, and how they get here. Nothing is
//! downloaded before someone asks.

mod catalogue;
mod download;
mod store;

pub use self::catalogue::{ModelInfo, model_named, models, usual_model};
pub use self::download::{Download, DownloadError, Expected, PATIENCE, fetch};
pub use self::store::{ModelDownload, ModelState, Models, ModelsState, Phase, Source};

#[cfg(test)]
mod tests;

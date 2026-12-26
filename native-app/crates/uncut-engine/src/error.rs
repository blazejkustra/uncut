use std::path::PathBuf;

use uncut_audio::AudioError;
use uncut_media::MediaError;
use uncut_model::Id;
use uncut_render::RenderError;

#[derive(Clone, Debug, thiserror::Error)]
pub enum EngineError {
    #[error("{error}")]
    Media {
        media: Option<Id>,
        error: MediaError,
    },
    #[error("{0}")]
    Render(RenderError),
    #[error("{0}")]
    Audio(AudioError),
    #[error("{message}")]
    Graphic { item: Id, message: String },
    #[error("{} is there already", .0.display())]
    Exists(PathBuf),
    /// A sentence for the user.
    #[error("{0}")]
    Refused(String),
    #[error("it was cancelled")]
    Cancelled,
}

impl From<RenderError> for EngineError {
    fn from(error: RenderError) -> Self {
        Self::Render(error)
    }
}

impl From<AudioError> for EngineError {
    fn from(error: AudioError) -> Self {
        Self::Audio(error)
    }
}

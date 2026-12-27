use std::path::PathBuf;

use uncut_audio::AudioError;
use uncut_media::MediaError;
use uncut_model::Id;
use uncut_render::RenderError;

use crate::graphics::InsertError;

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
    /// A sentence for the user.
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

impl From<InsertError> for EngineError {
    fn from(error: InsertError) -> Self {
        let InsertError {
            item,
            media,
            name,
            error,
        } = error;
        match error {
            MediaError::Cancelled => Self::Cancelled,
            error if media.is_some() => Self::Media { media, error },
            error => Self::Graphic {
                item,
                message: format!("The picture {name:?} in a graphic couldn't be read: {error}."),
            },
        }
    }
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

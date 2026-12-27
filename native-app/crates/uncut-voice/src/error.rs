use std::io;

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("The voice model stopped: {0}")]
    Model(#[from] candle_core::Error),
    #[error("The voice model couldn't be read: {0}")]
    File(#[from] io::Error),
    #[error("The voice model isn't one Uncut can use: {0}")]
    Unusable(String),
    /// A sentence for the user.
    #[error("{0}")]
    Refused(String),
}

pub(crate) type Result<T> = std::result::Result<T, VoiceError>;

pub(crate) fn unusable<T>(why: impl Into<String>) -> Result<T> {
    Err(VoiceError::Unusable(why.into()))
}

pub(crate) fn refused<T>(why: impl Into<String>) -> Result<T> {
    Err(VoiceError::Refused(why.into()))
}

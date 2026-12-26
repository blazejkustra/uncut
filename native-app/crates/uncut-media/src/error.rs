use std::io;

/// Why a media file, or a part of it, can't be used.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MediaError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Unreadable(String),
    #[error("{0} isn't installed")]
    MissingTool(&'static str),
    #[error("{0}")]
    Decoder(String),
    #[error("{0}")]
    Encoder(String),
    #[error("the disk is full")]
    DiskFull,
    #[error("nothing came out of {0} in time")]
    Stalled(&'static str),
    #[error("it was cancelled")]
    Cancelled,
}

impl MediaError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound(_) => "not-found",
            Self::Unsupported(_) => "unsupported",
            Self::Unreadable(_) => "unreadable",
            Self::MissingTool(_) => "missing-tool",
            Self::Decoder(_) => "decoder",
            Self::Encoder(_) => "encoder",
            Self::DiskFull => "disk-full",
            Self::Stalled(_) => "stalled",
            Self::Cancelled => "cancelled",
        }
    }

    pub(crate) fn unsupported(text: impl Into<String>) -> Self {
        Self::Unsupported(text.into())
    }

    pub(crate) fn unreadable(text: impl Into<String>) -> Self {
        Self::Unreadable(text.into())
    }
}

impl From<io::Error> for MediaError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::NotFound("no such file".into()),
            io::ErrorKind::PermissionDenied => Self::unreadable("permission denied"),
            io::ErrorKind::UnexpectedEof => Self::unreadable("the file ends too early"),
            io::ErrorKind::StorageFull => Self::DiskFull,
            _ => Self::unreadable(error.to_string()),
        }
    }
}

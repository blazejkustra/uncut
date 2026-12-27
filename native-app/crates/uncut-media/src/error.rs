use std::io;
use uncut_compat::trouble;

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
    /// ffmpeg ended with an error, whose words go to the log.
    pub(crate) fn ffmpeg_stopped(messages: &str, code: i32) -> Self {
        let said = format!("{} (exit {code})", last_words(messages));
        Self::Encoder(trouble::told("ffmpeg stopped before it was done", said))
    }

    pub(crate) fn damaged(messages: &str) -> Self {
        let words = "it may be damaged or not finished";
        Self::Decoder(trouble::told(words, last_words(messages)))
    }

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

    pub fn unsupported(text: impl Into<String>) -> Self {
        Self::Unsupported(text.into())
    }

    pub(crate) fn unreadable(text: impl Into<String>) -> Self {
        Self::Unreadable(text.into())
    }
}

fn last_words(messages: &str) -> String {
    const MOST: usize = 600;
    let lines: Vec<_> = messages.trim().lines().collect();
    let last = lines[lines.len().saturating_sub(3)..].join(" ");
    last.chars().take(MOST).collect()
}

impl From<io::Error> for MediaError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::NotFound("no such file".into()),
            io::ErrorKind::PermissionDenied => Self::unreadable("Uncut isn't allowed to read it"),
            io::ErrorKind::UnexpectedEof => Self::unreadable("the file ends too early"),
            io::ErrorKind::StorageFull => Self::DiskFull,
            _ => Self::unreadable(trouble::reason(&error)),
        }
    }
}

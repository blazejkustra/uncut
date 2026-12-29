#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerateReason {
    NoProject,
    UnknownGenerator,
    BadRequest,
    NeedsKey,
    KeysUnavailable,
    Failed,
}

impl GenerateReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoProject => "no-project",
            Self::UnknownGenerator => "unknown-generator",
            Self::BadRequest => "bad-request",
            Self::NeedsKey => "needs-key",
            Self::KeysUnavailable => "keys-unavailable",
            Self::Failed => "failed",
        }
    }
}

/// Never holds a key.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct GenerateError {
    pub reason: GenerateReason,
    pub message: String,
}

impl GenerateError {
    pub fn new(reason: GenerateReason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
        }
    }

    pub(super) fn bad(message: impl Into<String>) -> Self {
        Self::new(GenerateReason::BadRequest, message)
    }

    pub(super) fn failed(message: impl Into<String>) -> Self {
        Self::new(GenerateReason::Failed, message)
    }
}

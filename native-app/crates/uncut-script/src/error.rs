use std::fmt;

/// Why a graphic can't be drawn, in words that tell its author what to change.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{file}{}: {message}", Moment(.seconds))]
pub struct ScriptError {
    pub file: String,
    /// The moment that was asked for. None when the file didn't load.
    pub seconds: Option<f64>,
    pub message: String,
}

struct Moment<'a>(&'a Option<f64>);

impl fmt::Display for Moment<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.0 {
            Some(seconds) => write!(f, " at t = {}", (seconds * 1000.0).round() / 1000.0),
            None => Ok(()),
        }
    }
}

/// What is wrong with a value, and where it is within the nodes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fault {
    path: String,
    message: String,
    /// The script threw it, and the engine still holds the reason.
    pub is_thrown: bool,
}

pub(crate) type Read<T> = Result<T, Fault>;

pub(crate) fn fault<T>(message: impl Into<String>) -> Read<T> {
    Err(Fault::new(message))
}

impl Fault {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            path: String::new(),
            message: message.into(),
            is_thrown: false,
        }
    }

    pub fn in_field(self, name: &str) -> Self {
        self.after(&format!(".{name}"))
    }

    pub fn in_entry(self, index: usize) -> Self {
        self.after(&format!("[{index}]"))
    }

    pub fn in_node(mut self, label: &str) -> Self {
        if !self.path.is_empty() && !self.path.starts_with(['.', '[']) {
            self.path.insert_str(0, " > ");
        }
        self.after(label)
    }

    fn after(mut self, start: &str) -> Self {
        self.path.insert_str(0, start);
        self
    }
}

impl From<rquickjs::Error> for Fault {
    fn from(error: rquickjs::Error) -> Self {
        Self {
            is_thrown: error.is_exception(),
            ..Self::new(error.to_string())
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if !self.path.is_empty() {
            write!(f, "{}: ", self.path)?;
        }
        f.write_str(&self.message)
    }
}

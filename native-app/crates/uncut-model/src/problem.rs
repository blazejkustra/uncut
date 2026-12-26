use serde_json::{Value, json};

/// Something wrong with a project, an edit or a manifest, in words the user and agents read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub code: &'static str,
    pub path: String,
    pub message: String,
}

impl Problem {
    pub fn new(code: &'static str, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code,
            path: path.into(),
            message: message.into(),
        }
    }

    pub fn to_value(&self) -> Value {
        json!({"code": self.code, "path": self.path, "message": self.message})
    }
}

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use uncut_compat::json::stringify;

use crate::hosts::Picture;

#[derive(Clone, Debug, PartialEq)]
pub enum ToolPart {
    Text(String),
    Picture(Picture),
    /// In base64 already.
    Encoded {
        kind: String,
        data: String,
    },
}

/// What a call gives back. An error is for the agent to read: it can try another way.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolAnswer {
    pub parts: Vec<ToolPart>,
    pub is_error: bool,
}

impl ToolAnswer {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            parts: vec![ToolPart::Text(text.into())],
            is_error: false,
        }
    }

    /// JSON as one text.
    pub fn value(value: &Value) -> Self {
        Self::text(stringify(value))
    }

    pub fn refused(why: impl Into<String>) -> Self {
        Self {
            is_error: true,
            ..Self::text(why)
        }
    }

    pub fn refused_with(value: &Value) -> Self {
        Self::refused(stringify(value))
    }

    /// As `tools/call` answers.
    pub fn to_value(&self) -> Value {
        let parts = self.parts.iter().map(|part| match part {
            ToolPart::Text(text) => json!({ "type": "text", "text": text }),
            ToolPart::Picture(picture) => {
                let data = STANDARD.encode(&picture.bytes);
                json!({ "type": "image", "data": data, "mimeType": picture.kind })
            }
            ToolPart::Encoded { kind, data } => {
                json!({ "type": "image", "data": data, "mimeType": kind })
            }
        });
        let mut answer = json!({ "content": parts.collect::<Vec<_>>() });
        if self.is_error {
            answer["isError"] = true.into();
        }
        answer
    }
}

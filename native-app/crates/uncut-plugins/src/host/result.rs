//! What a plugin answers to a call.

use std::path::Path;

use serde_json::Value;
use uncut_compat::json::{Object, stringify};
use uncut_compat::text::first_units;
use uncut_store::folder_in_project;

use crate::discovery::Plugin;

const PICTURES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
pub const MOST_PICTURE_BYTES: usize = 5 * 1024 * 1024;

/// Where plugins that add media write their files, below the project.
pub const CAPTURES: &str = "media/captures";
const FLOWS: &str = "flows";

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    /// In base64.
    Picture {
        data: String,
        kind: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginResult {
    pub content: Vec<Content>,
    pub is_error: bool,
    /// What it asks of Uncut itself: a recording to bring in for example.
    pub declared: Option<Object>,
    pub structured: Option<Value>,
}

impl PluginResult {
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            content: vec![Content::Text(text.into())],
            is_error: true,
            ..Self::default()
        }
    }

    /// Of a `tools/call`: texts and pictures, and everything else as JSON text.
    pub fn read(answer: &Value) -> Self {
        let structured = answer.get("structuredContent");
        let listed = answer.get("content").and_then(Value::as_array);
        let mut content: Vec<_> = listed.into_iter().flatten().map(read_content).collect();
        if content.is_empty() {
            content.push(Content::Text(match (structured, listed) {
                (Some(structured), _) => stringify(structured),
                (None, Some(_)) => "(The plugin returned nothing.)".to_string(),
                (None, None) => stringify(answer),
            }));
        }
        let declared = structured.and_then(|all| all.get("uncut")?.as_object());
        Self {
            content,
            is_error: answer.get("isError") == Some(&Value::Bool(true)),
            declared: declared.cloned(),
            structured: structured.cloned(),
        }
    }

    /// Its first text.
    pub fn text(&self) -> &str {
        let mut texts = self.texts();
        texts.next().unwrap_or_default()
    }

    /// All of its texts in one line.
    pub fn said(&self) -> String {
        let all: Vec<_> = self.texts().collect();
        all.join(" ").trim().to_string()
    }

    pub fn first_text(&self) -> &str {
        self.texts().next().unwrap_or_default()
    }

    fn texts(&self) -> impl Iterator<Item = &str> {
        self.content.iter().filter_map(|content| match content {
            Content::Text(text) => Some(text.as_str()),
            Content::Picture { .. } => None,
        })
    }
}

fn read_content(content: &Value) -> Content {
    let text = |key: &str| content.get(key).and_then(Value::as_str);
    match (text("type"), text("text"), text("data"), text("mimeType")) {
        (Some("text"), Some(text), ..) => Content::Text(text.to_string()),
        (Some("image"), _, Some(data), Some(kind)) => read_picture(data, kind),
        _ => Content::Text(stringify(content)),
    }
}

fn read_picture(data: &str, kind: &str) -> Content {
    let bytes = data.len() / 4 * 3;
    if !PICTURES.contains(&kind) {
        return Content::Text(format!(
            "(The plugin sent an image of type {}; only PNG, JPEG, GIF and WebP are passed on, so \
             it was left out.)",
            first_units(kind, 60)
        ));
    }
    if bytes > MOST_PICTURE_BYTES {
        const MEGABYTE: usize = 1024 * 1024;
        return Content::Text(format!(
            "(The plugin sent a {} MB image; images over {} MB are left out.)",
            (bytes + MEGABYTE / 2) / MEGABYTE,
            MOST_PICTURE_BYTES / MEGABYTE
        ));
    }
    Content::Picture {
        data: data.to_string(),
        kind: kind.to_string(),
    }
}

/// What a call tells a plugin of the project, by what the plugin may do. Makes the folder for its
/// files.
pub fn context(plugin: &Plugin, project: Option<&Path>) -> Object {
    let mut context = Object::new();
    let Some(project) = project else {
        return context;
    };
    let mut tell = |key: &str, path: &Path| {
        context.insert(key.to_string(), path.display().to_string().into());
    };
    let (reads, writes) = (plugin.may("project:read"), plugin.may("media:write"));
    if reads {
        tell("uncut/projectDir", project);
    }
    if writes {
        match folder_in_project(project, CAPTURES) {
            Ok(_) => tell("uncut/captureDir", &project.join(CAPTURES)),
            Err(error) => tracing::warn!("a plugin gets no folder for its files: {error}"),
        }
    }
    if plugin.manifest.kind == "capture-source" && (reads || writes) {
        tell("uncut/flowsDir", &project.join(FLOWS));
    }
    context
}

//! Templates: briefs that Uncut fills from the open project, and whole films to fill with other
//! footage and words.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TemplateInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Markdown with places such as `{{footage}}`. Of a film, what it was made of.
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub builtin: Option<bool>,
    /// A film whose clips and words can be exchanged. None for a brief.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub film: Option<FilmTemplate>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilmTemplate {
    pub width: u32,
    pub height: u32,
    /// In frames.
    pub length: u64,
    pub fps: u32,
    pub places: Vec<FilmPlace>,
}

/// Something in the film that is exchanged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilmPlace {
    /// The item's id.
    pub id: String,
    pub kind: PlaceKind,
    /// The words that stand there, or the name of the clip.
    pub shown: String,
    /// In frames.
    pub start: u64,
    pub length: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaceKind {
    /// A video or a picture.
    Picture,
    Sound,
    Text,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveTemplate {
    pub template: TemplateInfo,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichTemplate {
    pub id: String,
}

/// A brief filled from the open project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateFilled {
    pub text: String,
    /// The places that the project has nothing for.
    pub missing: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveFilm {
    pub name: String,
    pub description: String,
}

/// What goes into a place of a film.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilledPlace {
    pub id: String,
    /// The id of a media of the open project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Puts the film on the open project's timeline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseFilm {
    pub id: String,
    pub places: Vec<FilledPlace>,
}

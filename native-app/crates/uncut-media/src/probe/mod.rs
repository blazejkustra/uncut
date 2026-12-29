//! What a media file is, from its headers. Nothing is decoded, and only `file` starts another
//! program, for the formats this module can't read.

mod codec;
mod ffprobe;
mod file;
mod fragments;
mod image;
mod movie;
mod svg;
mod track;

use serde::Serialize;

pub use ffprobe::{colour_of_stream, stream_colour};
pub(crate) use ffprobe::{main_picture, mastering_peak, of_type, streams};
pub(crate) use file::image_input;
pub use file::{
    AUDIO_EXTENSIONS, IMAGE_EXTENSIONS, VIDEO_EXTENSIONS, check_path, describe_failure,
    is_image_path, is_media_path, is_really_media, kind_by_name, probe_file, project_probe,
};
pub use svg::{MAX_SVG_BYTES, svg_size};

use crate::bytes::ByteSource;
use crate::{MediaError, MediaKind};
use uncut_model::MediaColour;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    #[serde(rename = "native")]
    Headers,
    Ffprobe,
    Svg,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    #[serde(serialize_with = "kind_text")]
    pub kind: MediaKind,
    pub container: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    /// The stored size, before `rotation`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// The most used frame duration as an exact rate ("60000/1001"), and as a number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps_value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_codec: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_codec: Option<String>,
    pub has_audio: bool,
    /// Clockwise degrees the picture is turned to be shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<u32>,
    /// The picture is also flipped, before it is turned.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creation_time: Option<String>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "colour_object"
    )]
    pub colour: Option<MediaColour>,
    pub via: Via,
}

impl Probe {
    fn new(kind: MediaKind, container: &str, via: Via) -> Self {
        Self {
            kind,
            container: container.into(),
            duration_seconds: None,
            width: None,
            height: None,
            fps: None,
            fps_value: None,
            video_codec: None,
            video_profile: None,
            audio_codec: None,
            has_audio: false,
            rotation: None,
            mirrored: false,
            creation_time: None,
            colour: None,
            via,
        }
    }

    fn set_rate(&mut self, numerator: u64, denominator: u64) {
        self.fps = Some(format!("{numerator}/{denominator}"));
        self.fps_value = Some(numerator as f64 / denominator as f64);
    }

    fn has_length(&self) -> bool {
        self.duration_seconds.is_some_and(|seconds| seconds > 0.0)
    }
}

fn kind_text<S: serde::Serializer>(kind: &MediaKind, serializer: S) -> Result<S::Ok, S::Error> {
    uncut_model::JsonField::to_value(kind).serialize(serializer)
}

fn colour_object<S: serde::Serializer>(
    colour: &Option<MediaColour>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let value = colour.as_ref().map(uncut_model::JsonField::to_value);
    value.serialize(serializer)
}

/// Reads the headers of an MP4, MOV, M4A, HEIC, PNG or JPEG file. Costs a few small reads, however
/// long the file is.
pub fn probe_headers(source: &dyn ByteSource) -> Result<Probe, MediaError> {
    let mut head = [0; 16];
    let count = source.read_up_to(0, &mut head)?;
    let head = &head[..count];
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return image::png(source);
    }
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return image::jpeg(source);
    }
    if head.get(4..8).is_some_and(movie::starts_file) {
        return movie::probe(source);
    }
    Err(MediaError::unsupported("not a format Uncut can read yet"))
}

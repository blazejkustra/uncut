//! Imports and exports run as jobs of the server: the request that starts one doesn't wait for it,
//! and a lost connection doesn't stop it.

use serde::{Deserialize, Serialize};
use uncut_model::{Frame, Id};

use crate::CanvasSize;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Import {
    pub paths: Vec<String>,
    /// Also puts the files on the timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop: Option<DropPlace>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DropPlace {
    pub frame: Frame,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Id>,
    /// What stands over later clips of the main track doesn't move along with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaves_overlays: Option<bool>,
    /// The opened sequences, the outermost first: frame and track are of the innermost one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inside: Vec<OpenedSequence>,
}

/// A sequence, and the item of the timeline around it that plays it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedSequence {
    pub item: Id,
    pub sequence: Id,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportStarted {
    pub job_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportJob {
    pub id: String,
    pub project_dir: String,
    pub total: usize,
    pub phase: ImportPhase,
    pub probed: usize,
    pub posters_done: usize,
    pub posters_total: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<ImportResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Started by an agent, which reports skipped and failed files itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportPhase {
    Queued,
    Probing,
    Adding,
    Posters,
    Done,
    Failed,
}

/// What an import did, file by file. The change of the project arrives as a snapshot.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub imported: Vec<ImportedFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitles: Option<Vec<ImportedSubtitles>>,
    /// The timeline that was built. What it lost on the way is in `failed`, under its path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<ImportedTimeline>,
    /// The format that the project took from its first video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<CanvasSize>,
    /// What else the user should know about how the files came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub skipped: Vec<SkippedFile>,
    pub failed: Vec<FailedFile>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedFile {
    pub path: String,
    pub id: Id,
    pub name: String,
    /// What read the file: `native`, `ffprobe` or `svg`.
    pub via: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedSubtitles {
    pub path: String,
    pub track: Id,
    pub cues: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedTimeline {
    pub path: String,
    pub clips: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedFile {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedFile {
    pub path: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    pub output: String,
    pub quality: ExportQuality,
    pub loudness: ExportLoudness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_lufs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overwrite: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitles: Option<ExportSubtitles>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burn_captions: Option<bool>,
    /// The languages of the captions in the picture, "spoken" for the words themselves. Without it
    /// those that the film shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption_languages: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<ExportRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<ExportVideo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_blur: Option<bool>,
    /// A review page: `output` is an HTML file with the video in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<bool>,
}

/// Writes the timeline to a file that other editors read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveTimeline {
    /// A path that ends in `.fcpxml` or `.edl`.
    pub output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overwrite: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTimeline {
    pub path: String,
    /// What the file can't carry, a sentence each.
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportStarted {
    pub job_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportAt {
    pub job_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasureLoudness {
    pub target_lufs: f64,
}

/// What an export would do to the mix for a loudness. Nothing for silence.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasuredLoudness {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain_db: Option<f64>,
    /// Of the mix as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lufs: Option<f64>,
    /// A newer question took its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<bool>,
}

/// About how large the file of an export becomes, wherever it is saved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeasuredExport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<f64>,
    /// A newer question or an export took its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportQuality {
    Draft,
    Standard,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportLoudness {
    Off,
    Normal,
    Quiet,
    Broadcast,
    Target,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportCodec {
    H264,
    Hevc,
    Prores422,
    Prores422hq,
    Prores4444,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportEncoder {
    Hardware,
    Software,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRange {
    pub from: Frame,
    /// The first frame after the range.
    pub to: Frame,
}

/// What is missing comes from the quality.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportVideo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<ExportCodec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoder: Option<ExportEncoder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate_mbps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_side: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSubtitles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<SubtitleFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<bool>,
    /// What the words are spoken in, where the captions don't know it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// A file and a track for each: "spoken", or the language of a translation. Without it there is
    /// one in the language that shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub languages: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleFormat {
    Srt,
    Vtt,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportJob {
    pub id: String,
    pub project_dir: String,
    pub name: String,
    pub output: String,
    pub quality: ExportQuality,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<ExportCodec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoder: Option<ExportEncoder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate_mbps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<bool>,
    pub loudness: ExportLoudness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_lufs: Option<f64>,
    pub phase: ExportPhase,
    /// 0 to 1.
    pub progress: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<ExportStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eta_seconds: Option<f64>,
    pub width: f64,
    pub height: f64,
    pub fps: f64,
    pub seconds: f64,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warnings: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitles_file: Option<String>,
    /// Those after the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_subtitles_files: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle_track: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burn_captions: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<ExportRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_blur: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportPhase {
    Queued,
    Preparing,
    Rendering,
    Done,
    Failed,
    Cancelled,
}

/// What a preparing export does now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportStep {
    pub kind: ExportStepKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportStepKind {
    Sound,
    Graphics,
    Shaders,
    Loudness,
    Reverse,
    /// Cutting people and things out.
    Vision,
    /// Finding faces.
    Faces,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn assert_same_wire<T: Serialize + serde::de::DeserializeOwned>(wire: Value) {
        let read: T = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(read).unwrap(), wire);
    }

    #[test]
    fn jobs_have_the_wire_shape_of_today() {
        assert_same_wire::<ImportJob>(json!({
            "id": "a", "projectDir": "/p", "total": 2, "phase": "done", "probed": 2,
            "postersDone": 0, "postersTotal": 0,
            "result": {
                "imported": [{ "path": "/a.mp4", "id": "m-a", "name": "a", "via": "native" }],
                "skipped": [], "failed": [{ "path": "/b", "message": "gone" }],
            },
        }));
        assert_same_wire::<Export>(json!({
            "output": "/a.mov", "quality": "high", "loudness": "normal",
            "video": { "codec": "prores422hq", "bitrateMbps": 12.5 },
        }));
    }
}

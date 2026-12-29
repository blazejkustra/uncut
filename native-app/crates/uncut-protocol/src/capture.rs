//! Recordings: takes of this Mac on their way into the project, and devices through Argent.

use serde::{Deserialize, Serialize};
use uncut_model::Id;

pub const ARGENT_INSTALL: &str = "npm i -g @swmansion/argent@latest";
/// The plugin that records devices.
pub const ARGENT_PLUGIN: &str = "argent.capture";
/// The reason of a refusal without that plugin.
pub const NO_ARGENT: &str = "no-argent";
/// Where the takes are, in the project.
pub const CAPTURE_FOLDER: &str = "media/captures";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TakeKind {
    Voiceover,
    Camera,
    Screen,
    /// The sound of the Mac.
    System,
}

/// Where the camera is seen over the recorded screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MultiLayout {
    #[serde(rename = "tl")]
    TopLeft,
    #[serde(rename = "tr")]
    TopRight,
    #[serde(rename = "bl")]
    BottomLeft,
    #[default]
    #[serde(rename = "br")]
    BottomRight,
    #[serde(rename = "side")]
    Beside,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveTake {
    pub path: String,
    pub kind: TakeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The frame of the timeline it goes to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_at: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTake {
    pub media_id: Id,
    pub name: String,
    pub seconds: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_id: Option<Id>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiPart {
    pub path: String,
    pub kind: TakeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// How much later than the first part it started.
    pub offset_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_ms: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveMulti {
    pub parts: Vec<MultiPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<MultiLayout>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedPart {
    pub media_id: Id,
    pub kind: TakeKind,
    pub name: String,
    /// In the project.
    pub file: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacedPart {
    pub item_id: Id,
    pub track_id: Id,
    pub kind: TakeKind,
    pub start: f64,
    #[serde(rename = "in")]
    pub media_from: f64,
    pub duration: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedMulti {
    pub name: String,
    pub seconds: f64,
    /// In the project.
    pub folder: String,
    pub media: Vec<SavedPart>,
    pub items: Vec<PlacedPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Id>,
    /// Parts that hold nothing to play, in sentences.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
}

/// A take of this Mac that never got into the project, as Uncut ended before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnfinishedTake {
    pub id: String,
    /// The whole path of its folder, or of its only file.
    pub path: String,
    pub seconds: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichTake {
    pub id: String,
}

/// Records the flow of a take again and puts the new take in its place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShootAgain {
    pub media_id: Id,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShotAgain {
    pub name: String,
    /// What it did to clips, in sentences.
    pub warnings: Vec<String>,
}

/// A simulator, an emulator or a phone that Argent sees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureDevice {
    pub id: String,
    pub platform: String,
    pub name: String,
    pub state: String,
    pub recordable: bool,
    /// Why it can't be recorded, in a few words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Off now, and Argent can start it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bootable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRecording {
    pub device: String,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureState {
    pub installed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The command that installs Argent.
    pub install: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    pub devices: Vec<CaptureDevice>,
    pub recording: Vec<DeviceRecording>,
    /// The names of the flows that are saved in the project.
    #[serde(default)]
    pub flows: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Orientation {
    Portrait,
    LandscapeLeft,
    LandscapeRight,
    PortraitUpsideDown,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_touches: Option<bool>,
    /// Leaves out the parts in which the screen doesn't change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_static: Option<bool>,
    /// 1 to 600.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<Orientation>,
    /// An app that is opened before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartCapture {
    pub device: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<CaptureOptions>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureStarted {
    pub device: String,
    pub started_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichDevice {
    pub device: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootedDevice {
    /// The id it's recorded by.
    pub device: String,
    pub name: String,
}

/// A take while a saved flow is replayed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordFlow {
    pub device: String,
    pub flow: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_touches: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<Orientation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
}

impl TakeKind {
    pub fn is_sound(self) -> bool {
        matches!(self, Self::Voiceover | Self::System)
    }
}

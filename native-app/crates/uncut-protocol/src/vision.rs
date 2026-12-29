//! Edits that follow what is seen in the footage. They are answered once the edit is made.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reframe {
    pub item_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f64>,
}

/// Texts that go behind whoever is in the clip under them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PutBehind {
    pub item_ids: Vec<String>,
}

/// Clips to cut wherever their videos go on with another shot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitAtShots {
    pub item_ids: Vec<String>,
}

/// Recordings of the same thing that go to where they heard the same.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineUpBySound {
    pub item_ids: Vec<String>,
    /// The one that is heard from then on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_id: Option<String>,
}

/// In pixels of the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrawnBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackObject {
    /// What follows.
    pub item_id: String,
    /// The clip with the object.
    pub target_id: String,
    /// The frame of the timeline on which the box was drawn.
    pub frame: f64,
    #[serde(rename = "box")]
    pub area: DrawnBox,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackedItem {
    pub item_id: String,
}

/// A recording that somebody most likely made for its sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BestSound {
    pub item_id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisionEdited {
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// True when somebody stopped it: nothing was changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<bool>,
    /// After recordings were lined up: the one to hear, when others are heard too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_sound: Option<BestSound>,
}

impl VisionEdited {
    pub fn stopped() -> Self {
        Self {
            stopped: Some(true),
            ..Self::default()
        }
    }
}

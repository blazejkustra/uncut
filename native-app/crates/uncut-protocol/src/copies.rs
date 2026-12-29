//! What is made of footage in the background, for the preview to play in its place.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyPhase {
    Queued,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyWait {
    Export,
}

/// The small copy of a media, or with `reverse` a backwards one, or with `vision` what was seen in
/// it. Media that needs none has no state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyState {
    pub media_id: String,
    pub phase: ProxyPhase,
    /// Changes with the file that the copy is made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<f64>,
    /// What a queued one waits for, besides those before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<ProxyWait>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverse: Option<ReversedPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<VisionPart>,
}

/// Frames of a media, counted at the rate of the project. `to` isn't part of it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReversedPart {
    pub from: f64,
    pub to: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VisionOutput {
    Matte,
    Faces,
    Track,
    /// Whoever a reframed clip keeps in the picture.
    Lead,
    People,
    /// Whoever is in the shots of the film that just got another shape.
    Film,
    /// Where shots start in a clip's video.
    Shots,
    /// Where recordings heard the same.
    Sounds,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VisionMode {
    Person,
    Subject,
}

/// Seconds of a media.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VisionPart {
    pub output: VisionOutput,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<VisionMode>,
    pub start: f64,
    pub end: f64,
    /// The item that is changed after it, and the clip it follows something in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Those that were found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces: Option<Vec<FoundFace>>,
}

/// A face and the seconds of the media in which it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FoundFace {
    pub id: u32,
    pub from: f64,
    pub to: f64,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn states_have_the_wire_shape_of_today() {
        let part = json!({ "mediaId": "m", "phase": "failed", "key": "0123456789ab",
            "error": "ffmpeg isn't installed.", "reverse": { "from": 0.0, "to": 60.0 } });
        let vision = json!({ "mediaId": "m", "phase": "queued", "progress": 0.0, "waiting": "export",
            "vision": { "output": "matte", "mode": "person", "start": 0.0, "end": 2.5 } });
        for wire in [json!({ "mediaId": "m", "phase": "done" }), part, vision] {
            let state: ProxyState = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(serde_json::to_value(&state).unwrap(), wire);
        }
    }
}

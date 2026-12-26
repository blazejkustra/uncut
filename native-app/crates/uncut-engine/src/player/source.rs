//! One file as a program: a project of one clip, so that it plays like any other.

use std::sync::Arc;

use serde_json::json;
use uncut_core::Timeline;
use uncut_media::{MediaError, MediaFile, MediaKind};
use uncut_model::{Id, JsonField, Project};

/// Canvas of a file without pictures.
const SOUND_ONLY: (u32, u32) = (1920, 1080);
/// How long a still shows, in seconds.
const STILL: f64 = 5.0;

pub fn program_of(file: &MediaFile, media: &Id, fps: f64) -> Result<Arc<Timeline>, MediaError> {
    let probe = file.probe();
    let picture = file.info();
    let size = picture.map_or(SOUND_ONLY, |info| {
        let (width, height) = info.size;
        if info.rotation.swaps_sides() {
            (height, width)
        } else {
            (width, height)
        }
    });
    let is_still = probe.kind == MediaKind::Image;
    let seconds = match picture {
        _ if is_still => STILL,
        Some(info) => info.end.seconds(),
        None => probe.duration_seconds.unwrap_or(0.0),
    };
    // A length that went through decimals must not fall just short of its last frame.
    let frames = (seconds * fps + 1e-3).floor().max(1.0);
    let (kind, item) = match picture {
        Some(_) if is_still => ("image", "clip"),
        Some(_) => ("video", "clip"),
        None => ("audio", "audio"),
    };
    let track = if item == "clip" { "video" } else { "audio" };
    let project = json!({
        "format": "uncut/0",
        "name": "Source",
        "canvas": { "width": size.0, "height": size.1, "fps": fps },
        "media": [{
            "id": media, "name": media, "path": media, "kind": kind,
            "probe": {
                "frames": frames, "width": size.0, "height": size.1, "hasAudio": probe.has_audio,
            },
        }],
        "tracks": [{
            "id": "source", "name": "Source", "kind": track,
            "items": [{
                "id": "source", "type": item, "media": media,
                "start": 0, "in": 0, "duration": frames,
            }],
        }],
    });
    let project = Project::from_value(project)
        .map_err(|error| MediaError::Unreadable(format!("it can't be played: {error}")))?;
    Ok(Arc::new(Timeline::new(&Arc::new(project))))
}

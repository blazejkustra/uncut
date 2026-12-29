//! Where the parts of one recording go: all at the same moment, each on a track of its own, grouped.
//! Nothing that is there moves.

use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::{Canvas, Frame, Id, Op, Project, Track, TrackKind};

use super::PlacedItem;
use super::fields::{Fields, NewTrack};
use super::room::is_free;
use crate::arrange::unique_id;

const SIDE_SCREEN: f64 = 0.64;
const BUBBLE: f64 = 0.3;
const BUBBLE_MARGIN: f64 = 0.04;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PartKind {
    Screen,
    Camera,
    Voice,
    MacSound,
}

/// Where the camera is seen beside a recorded screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraPlace {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
    Beside,
}

/// A media of the project, or one that the same edit adds before.
#[derive(Clone, Debug)]
pub struct TakePart {
    pub media: Id,
    pub kind: PartKind,
    pub frames: Frame,
    /// How much later than the first one it started.
    pub offset_ms: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedPart {
    pub item: PlacedItem,
    pub kind: PartKind,
    /// The frame of its media that the item starts with.
    pub media_from: Frame,
    pub duration: Frame,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacedParts {
    pub ops: Vec<Op>,
    /// In the order the parts came in.
    pub items: Vec<PlacedPart>,
    pub group: Option<Id>,
}

/// A box in pixels of the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub fills: bool,
    pub radius: f64,
}

/// The boxes of the screen, when it doesn't keep the whole picture, and of the camera.
pub fn layout_boxes(place: CameraPlace, width: f64, height: f64) -> (Option<LayoutBox>, LayoutBox) {
    if place == CameraPlace::Beside {
        let split = even(width * SIDE_SCREEN);
        let screen = LayoutBox {
            x: 0.0,
            y: 0.0,
            width: split,
            height,
            fills: false,
            radius: 0.0,
        };
        let camera = LayoutBox {
            x: split,
            width: width - split,
            fills: true,
            ..screen
        };
        return (Some(screen), camera);
    }
    let short = width.min(height);
    let size = even(short * BUBBLE);
    let margin = (short * BUBBLE_MARGIN).round();
    let is_left = matches!(place, CameraPlace::TopLeft | CameraPlace::BottomLeft);
    let is_top = matches!(place, CameraPlace::TopLeft | CameraPlace::TopRight);
    let far = |length: f64| length - margin - size;
    let camera = LayoutBox {
        x: if is_left { margin } else { far(width) },
        y: if is_top { margin } else { far(height) },
        width: size,
        height: size,
        fills: true,
        radius: size / 2.0,
    };
    (None, camera)
}

fn even(length: f64) -> f64 {
    ((length / 2.0).round() * 2.0).max(2.0)
}

/// The screen goes on the nearest free video track above the main one, the camera on one above the
/// screen, the voice on a "Voiceover" track and the sound of the Mac on a "Mac sound" track.
pub fn place_parts(
    project: &Project,
    parts: &[TakePart],
    at: Frame,
    place: CameraPlace,
    taken: &mut HashSet<Id>,
) -> PlacedParts {
    let mut parts: Vec<_> = parts.iter().filter(|part| part.frames > 0.0).collect();
    let order: Vec<_> = parts.iter().map(|part| part.media.clone()).collect();
    parts.sort_by_key(|part| part.kind);
    let (skipped, duration) = aligned(&parts, project.canvas.fps);
    let mut lanes = PartLanes {
        tracks: project.tracks.clone(),
        used: HashSet::new(),
        start: at.floor().max(0.0),
        duration,
        ops: Vec::new(),
    };
    let group = (parts.len() > 1).then(|| unique_id("take", taken));
    let has_screen = parts
        .first()
        .is_some_and(|part| part.kind == PartKind::Screen);
    let Canvas { width, height, .. } = project.canvas;
    let (screen_box, camera_box) = layout_boxes(place, width, height);
    let mut screen_track = None;
    let mut items = Vec::new();
    for (part, media_from) in parts.into_iter().zip(skipped) {
        let (track, shape) = match part.kind {
            PartKind::Screen => {
                let track = lanes.video(lanes.main_index(), "Screen", "screen", taken);
                screen_track = Some(track.clone());
                (track, screen_box)
            }
            PartKind::Camera => {
                let below = screen_track.as_ref().and_then(|id| lanes.index_of(id));
                let below = below.unwrap_or_else(|| lanes.main_index());
                let track = lanes.video(below, "Camera", "camera", taken);
                (track, has_screen.then_some(camera_box))
            }
            PartKind::Voice => (lanes.audio("Voiceover", "voiceover", taken), None),
            PartKind::MacSound => (lanes.audio("Mac sound", "mac-sound", taken), None),
        };
        let item_type = match part.kind {
            PartKind::Screen | PartKind::Camera => "clip",
            PartKind::Voice | PartKind::MacSound => "audio",
        };
        let item = unique_id(item_type, taken);
        let mut fields = Fields::new()
            .text("id", &item)
            .text("type", item_type)
            .text("media", &part.media)
            .number("in", media_from)
            .number("start", lanes.start)
            .number("duration", duration);
        if let Some(group) = &group {
            fields = fields.text("group", group);
        }
        if let Some(shape) = shape {
            fields = fields.value("transform", shape.transform());
        }
        lanes.ops.push(fields.insert_on(&track));
        lanes.used.insert(track.clone());
        let placed = PlacedPart {
            item: PlacedItem {
                item,
                track,
                start: lanes.start,
            },
            kind: part.kind,
            media_from,
            duration,
        };
        items.push((order.iter().position(|media| *media == part.media), placed));
    }
    items.sort_by_key(|(place, _)| *place);
    PlacedParts {
        ops: lanes.ops,
        items: items.into_iter().map(|(_, item)| item).collect(),
        group,
    }
}

/// The frames each part leaves out at its head so that all start when the last one did, and the
/// length that all of them have.
fn aligned(parts: &[&TakePart], fps: f64) -> (Vec<Frame>, Frame) {
    let offset = |part: &&TakePart| part.offset_ms.max(0.0);
    let last = parts.iter().map(offset).fold(0.0, f64::max);
    let skipped = parts
        .iter()
        .map(|part| ((last - offset(part)) * fps / 1000.0).round());
    let skipped: Vec<Frame> = skipped.collect();
    let lengths = parts.iter().zip(&skipped);
    let lengths = lengths.map(|(part, skipped)| part.frames.floor() - skipped);
    let duration = lengths.fold(f64::INFINITY, f64::min).max(1.0);
    (skipped, duration)
}

impl LayoutBox {
    fn transform(self) -> serde_json::Value {
        Fields::new()
            .number("x", self.x)
            .number("y", self.y)
            .number("w", self.width)
            .number("h", self.height)
            .text("fit", if self.fills { "cover" } else { "contain" })
            .when(self.radius > 0.0, |fields| {
                fields.number("radius", self.radius)
            })
            .into_value()
    }
}

/// The tracks as the ops so far leave them.
struct PartLanes {
    tracks: Vec<Arc<Track>>,
    used: HashSet<Id>,
    start: Frame,
    duration: Frame,
    ops: Vec<Op>,
}

impl PartLanes {
    fn main_index(&self) -> usize {
        let main = self.tracks.iter().position(|track| track.is_main());
        main.unwrap_or(0)
    }

    fn index_of(&self, track: &str) -> Option<usize> {
        self.tracks.iter().position(|other| other.id == track)
    }

    fn has_room(&self, track: &Track) -> bool {
        track.locked != Some(true)
            && !track.is_main()
            && !self.used.contains(&track.id)
            && is_free(track, self.start, self.duration)
    }

    fn video(&mut self, below: usize, name: &str, base: &str, taken: &mut HashSet<Id>) -> Id {
        let mut above = self.tracks[..below].iter().rev();
        let free = above.find(|track| track.kind == TrackKind::Video && self.has_room(track));
        match free {
            Some(track) => track.id.clone(),
            None => self.add(TrackKind::Video, below, name, base, taken),
        }
    }

    fn audio(&mut self, name: &str, base: &str, taken: &mut HashSet<Id>) -> Id {
        let mut tracks = self.tracks.iter();
        let free = tracks.find(|track| {
            track.kind == TrackKind::Audio && is_named(&track.name, name) && self.has_room(track)
        });
        match free {
            Some(track) => track.id.clone(),
            None => self.add(TrackKind::Audio, self.tracks.len(), name, base, taken),
        }
    }

    fn add(
        &mut self,
        kind: TrackKind,
        index: usize,
        name: &str,
        base: &str,
        taken: &mut HashSet<Id>,
    ) -> Id {
        let same = self
            .tracks
            .iter()
            .filter(|track| is_named(&track.name, name));
        let new = NewTrack {
            id: unique_id(base, taken),
            kind,
            name: match same.count() {
                0 => name.to_owned(),
                others => format!("{name} {}", others + 1),
            },
        };
        self.ops.push(match kind {
            TrackKind::Audio => new.last(),
            TrackKind::Video | TrackKind::Text => new.at(index),
        });
        let track = Track::new(new.id.clone(), kind, new.name, Vec::new());
        self.tracks.insert(index, Arc::new(track));
        new.id
    }
}

/// "Voiceover 2" is, "Voiceovers" isn't.
fn is_named(track: &str, name: &str) -> bool {
    let start = track.get(..name.len());
    let next = track.as_bytes().get(name.len());
    start.is_some_and(|start| start.eq_ignore_ascii_case(name))
        && !next.is_some_and(|next| next.is_ascii_alphanumeric() || *next == b'_')
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use uncut_model::JsonField;

    use super::*;
    use crate::arrange::taken_ids;

    fn part(media: &str, kind: PartKind, frames: f64, offset_ms: f64) -> TakePart {
        TakePart {
            media: media.to_owned(),
            kind,
            frames,
            offset_ms,
        }
    }

    #[test]
    fn a_take_is_grouped_and_leaves_what_is_there_alone() {
        let clip = json!({ "id": "old", "type": "clip", "media": "m", "in": 0, "start": 60, "duration": 40 });
        let project = json!({
            "format": "uncut/0", "name": "Film", "media": [],
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "tracks": [
                { "id": "top", "kind": "video", "name": "Overlay", "items": [clip] },
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] },
                { "id": "v", "kind": "audio", "name": "Voiceover", "items": [] },
            ],
        });
        let project = Project::from_value(project).unwrap();
        let parts = [
            part("voice", PartKind::Voice, 90.0, 100.0),
            part("camera", PartKind::Camera, 92.0, 0.0),
            part("screen", PartKind::Screen, 91.0, 100.0),
            part("mac", PartKind::MacSound, 95.0, 100.0),
        ];
        let mut taken = taken_ids(&project);
        let placed = place_parts(&project, &parts, 30.0, CameraPlace::BottomRight, &mut taken);
        let ops: Vec<Value> = placed.ops.iter().map(JsonField::to_value).collect();
        let tracks: Vec<_> = ops.iter().filter(|op| op["op"] == "add_track").collect();
        assert_eq!(tracks.len(), 3, "{ops:?}");
        assert_eq!(
            (&tracks[0]["track"]["name"], &tracks[0]["index"]),
            (&json!("Screen"), &json!(1))
        );
        assert_eq!(
            (&tracks[1]["track"]["name"], &tracks[1]["index"]),
            (&json!("Camera"), &json!(1))
        );
        assert_eq!(tracks[2]["track"]["name"], "Mac sound");
        let items: Vec<_> = ops.iter().filter(|op| op["op"] == "insert_item").collect();
        for op in &items {
            assert_eq!(
                (&op["item"]["start"], &op["item"]["duration"]),
                (&json!(30), &json!(89))
            );
            assert_eq!(op["item"]["group"], "take-1");
        }
        assert_eq!(items[1]["item"]["in"], 3);
        assert_eq!(
            items[1]["item"]["transform"],
            json!({ "x": 1553, "y": 713, "w": 324, "h": 324, "fit": "cover", "radius": 162 })
        );
        let kinds: Vec<_> = placed.items.iter().map(|item| item.kind).collect();
        assert_eq!(kinds, parts.map(|part| part.kind));
        assert_eq!(placed.items[0].item.track, "v");
    }

    #[test]
    fn a_camera_alone_fills_the_picture() {
        let project = json!({
            "format": "uncut/0", "name": "Film", "media": [],
            "canvas": { "width": 1080, "height": 1920, "fps": 30 },
            "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] }],
        });
        let project = Project::from_value(project).unwrap();
        let parts = [part("camera", PartKind::Camera, 90.0, 0.0)];
        let mut taken = taken_ids(&project);
        let placed = place_parts(&project, &parts, 0.0, CameraPlace::Beside, &mut taken);
        assert_eq!(placed.group, None);
        assert_eq!(placed.ops[1].to_value()["item"].get("transform"), None);
    }
}

//! Device frames: another device for one, and the footage on its screen.

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_compat::number::round;
use uncut_model::{
    Canvas, DeleteItem, Fit, Id, Item, ItemType, JsonField as _, MediaKind, Object, Track,
    TrackKind, Transform,
};

use super::desk::{Desk, Spot};
use super::fields::{Fields, NewTrack};
use super::room::is_free;
use super::{Plan, Planned};
use crate::arrange::{taken_ids, unique_id};
use crate::builtin::DRAWN_COMPONENTS;
use crate::clip_box::Rect;
use crate::component::component_box;

pub(super) const DEVICE_FRAME: &str = "component.device-frame";
/// The usual height, as a share of the canvas.
const TALL: f64 = 0.86;
const GONE: &str = "That device frame isn't in the project any more.";
const EMPTY: &str = "This device frame has no footage under it.";

/// Where a new frame goes: in the middle of the canvas, or around a point of it.
pub(super) fn usual_place(canvas: &Canvas, around: Option<(f64, f64)>) -> Value {
    let size = &spec_of("phone")["size"];
    let height = canvas.height * TALL;
    let width = height * length(size, "width") / length(size, "height");
    let (x, y) = match around {
        Some((x, y)) => (x - width / 2.0, y - height / 2.0),
        None => ((canvas.width - width) / 2.0, (canvas.height - height) / 2.0),
    };
    let [x, y, w, h] = [x, y, width, height].map(|side| number(round(side)));
    json!({ "x": x, "y": y, "w": w, "h": h })
}

/// What the manifest says of a device.
fn spec_of(device: &str) -> &'static Value {
    let mut manifests = DRAWN_COMPONENTS.iter();
    let manifest = manifests.find(|manifest| manifest["id"] == DEVICE_FRAME);
    let screens = manifest.map_or(&Value::Null, |manifest| &manifest["component"]["screens"]);
    match &screens[device] {
        Value::Null => &screens["phone"],
        spec => spec,
    }
}

fn length(size: &Value, key: &str) -> f64 {
    size[key].as_f64().unwrap_or_default()
}

/// Where the footage goes under a frame that is drawn `scale` as large about its middle.
fn screen_of(device: &str, area: Rect, scale: f64) -> Object {
    let spec = spec_of(device);
    let across = area.w / length(&spec["size"], "width");
    let down = area.h / length(&spec["size"], "height");
    let screen = &spec["screen"];
    let (middle_x, middle_y) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
    let x = area.x + length(screen, "x") * across;
    let y = area.y + length(screen, "y") * down;
    let sides = [
        ("x", middle_x + (x - middle_x) * scale),
        ("y", middle_y + (y - middle_y) * scale),
        ("w", length(screen, "width") * across * scale),
        ("h", length(screen, "height") * down * scale),
    ];
    let fields = sides
        .into_iter()
        .fold(Fields::new(), |fields, (key, side)| {
            fields.number(key, round(side))
        });
    let radius = round(length(screen, "radius") * across.min(down) * scale);
    fields
        .text("fit", "cover")
        .when(radius > 0.0, |fields| fields.number("radius", radius))
        .into_object()
}

fn device_of(frame: &Item) -> &str {
    let device = frame.props.as_ref().and_then(|props| props.get("device"));
    device.and_then(Value::as_str).unwrap_or("phone")
}

/// The frame's box without its keys, and how large it is drawn about its middle.
fn rest_of(frame: &Item, canvas: &Canvas) -> Option<(Rect, f64)> {
    let still = Item {
        keys: None,
        ..frame.clone()
    };
    let rest = component_box(&still, canvas, 0.0)?;
    Some((rest.area, rest.scale))
}

fn screen_under(frame: &Item, canvas: &Canvas) -> Option<Object> {
    let (area, scale) = rest_of(frame, canvas)?;
    Some(screen_of(device_of(frame), area, scale))
}

/// The keys that move the frame, as they move its screen.
fn screen_keys(frame: &Item, canvas: &Canvas) -> Vec<Value> {
    let Some((area, scale)) = rest_of(frame, canvas) else {
        return Vec::new();
    };
    let screen = Value::Object(screen_of(device_of(frame), area, scale));
    let (across, down) = (length(&screen, "x") - area.x, length(&screen, "y") - area.y);
    let keys = frame.keys.iter().flatten();
    let moving = keys.filter(|key| key.x.or(key.y).or(key.opacity).is_some());
    let keys = moving.map(|key| {
        let mut moved = json!({ "frame": number(key.frame) });
        if let Some(ease) = &key.ease {
            moved["ease"] = ease.to_value();
        }
        let values = [
            ("x", key.x.map(|x| round(x + across))),
            ("y", key.y.map(|y| round(y + down))),
            ("opacity", key.opacity),
        ];
        for (name, value) in values {
            if let Some(value) = value {
                moved[name] = number(value);
            }
        }
        moved
    });
    keys.collect()
}

/// What puts a clip back on the screen of a frame. Its own fade and zoom stay.
fn aligned(frame: &Item, clip: &Item, canvas: &Canvas) -> Option<Fields> {
    let mut transform = screen_under(frame, canvas)?;
    let own = clip.transform.as_ref();
    let kept = [
        ("opacity", own.and_then(|own| own.opacity)),
        ("scale", own.and_then(|own| own.scale)),
    ];
    for (name, value) in kept {
        if let Some(value) = value {
            transform.insert(name.to_owned(), number(value));
        }
    }
    let zooms = clip.keys.iter().flatten().filter_map(|key| {
        let mut zoom = json!({ "frame": number(key.frame) });
        if let Some(ease) = &key.ease {
            zoom["ease"] = ease.to_value();
        }
        zoom["scale"] = number(key.scale?);
        Some(zoom)
    });
    let mut keys = screen_keys(frame, canvas);
    keys.extend(zooms);
    keys.sort_by(|one, other| length(one, "frame").total_cmp(&length(other, "frame")));
    let fields = Fields::new().value("transform", transform.into());
    Some(match keys.is_empty() {
        true => fields.null("keys"),
        false => fields.value("keys", keys.into()),
    })
}

fn is_on(screen: &Object, transform: &Transform) -> bool {
    let sides = [
        ("x", transform.x),
        ("y", transform.y),
        ("w", transform.w),
        ("h", transform.h),
    ];
    sides
        .iter()
        .all(|(name, side)| screen.get(*name).and_then(Value::as_f64) == *side)
}

impl Desk {
    fn device_frame(&self, frame: &str) -> Result<Spot<'_>, String> {
        let spot = self.editable(frame).map_err(|why| match self.find(frame) {
            Some(_) => why,
            None => GONE.to_owned(),
        })?;
        let is_frame = spot.item.component.as_deref() == Some(DEVICE_FRAME);
        is_frame.then_some(spot).ok_or_else(|| GONE.to_owned())
    }

    /// The clip on the screen of a device frame: under it, over the main track, at the same time,
    /// the one with the screen's box first.
    pub fn screen_clip(&self, frame: &str) -> Option<Spot<'_>> {
        let frame = self.find(frame)?;
        if frame.item.component.as_deref() != Some(DEVICE_FRAME) {
            return None;
        }
        let screen = screen_under(frame.item, &self.project().canvas)?;
        let below = frame.lane + 1..self.project().tracks.len();
        let tracks = below.filter(|lane| {
            let track = &self.project().tracks[*lane];
            track.kind == TrackKind::Video && !track.is_main()
        });
        let clips = tracks.flat_map(|lane| self.spots_on(lane)).filter(|spot| {
            spot.item.item_type == ItemType::Clip
                && spot.item.transform.is_some()
                && spot.start < frame.end()
                && spot.end() > frame.start
        });
        let clips: Vec<Spot> = clips.collect();
        let transform = |spot: &Spot| spot.item.transform.clone();
        let on_screen = |spot: &&Spot| transform(spot).is_some_and(|it| is_on(&screen, &it));
        let as_long = |spot: &&Spot| {
            spot.start == frame.start
                && spot.item.duration == frame.item.duration
                && transform(spot).and_then(|it| it.fit) == Some(Fit::Cover)
        };
        let found = clips.iter().find(on_screen);
        found.or_else(|| clips.iter().find(as_long)).copied()
    }

    /// Another device keeps the height and the middle of the frame, and its footage follows the new
    /// screen.
    pub fn set_device(&self, frame: &str, device: &str) -> Planned {
        let spot = self.device_frame(frame)?;
        let canvas = &self.project().canvas;
        let mut props = spot.item.props.clone().unwrap_or_default();
        props.insert("device".to_owned(), device.into());
        if device != "browser" {
            props.shift_remove("url");
        }
        let (rest, _) = rest_of(spot.item, canvas).ok_or(GONE)?;
        let size = &spec_of(device)["size"];
        let width = rest.h * length(size, "width") / length(size, "height");
        let transform = Transform {
            x: Some(round(rest.x + rest.w / 2.0 - width / 2.0)),
            y: Some(round(rest.y)),
            w: Some(round(width)),
            h: Some(round(rest.h)),
            ..spot.item.transform.clone().unwrap_or(Transform::new())
        };
        let next = Item {
            props: Some(props.clone()),
            transform: Some(transform.clone()),
            ..Item::clone(spot.item)
        };
        let set = Fields::new()
            .value("props", props.into())
            .value("transform", transform.to_value());
        let mut ops = vec![set.update(frame)];
        if let Some(clip) = self.screen_clip(frame) {
            let set = aligned(&next, clip.item, canvas);
            ops.extend(set.map(|set| set.update(&clip.item.id)));
        }
        Ok(Plan::new(ops, format!("Set device frame to {device}")))
    }

    /// Puts footage on the screen of a device frame, or takes it out.
    pub fn set_screen(&self, frame: &str, media: Option<&str>) -> Planned {
        let spot = self.device_frame(frame)?;
        let clip = self.screen_clip(frame);
        let Some(media) = media else {
            return Ok(clip.map_or_else(Plan::default, |clip| {
                let gone = DeleteItem::new(clip.item.id.clone());
                Plan::new(vec![gone.into()], "Remove the device frame's footage")
            }));
        };
        let media = self.media(media);
        let media = media.filter(|media| media.kind != MediaKind::Audio);
        let media = media.ok_or("Pick a video or an image for the screen.")?;
        let is_video = media.kind == MediaKind::Video;
        let frames = media.probe.as_ref().and_then(|probe| probe.frames);
        let loops = is_video && frames.is_some_and(|frames| frames < spot.item.duration);
        if let Some(clip) = clip {
            let set = Fields::new().text("media", &media.id);
            let set = match is_video {
                true => set.number("in", 0.0),
                false => set.null("in"),
            };
            let set = match loops {
                true => set.flag("loop", true),
                false => set.null("loop"),
            };
            let ops = vec![set.update(&clip.item.id)];
            return Ok(Plan::new(ops, "Change the device frame's footage"));
        }
        let canvas = &self.project().canvas;
        let screen = screen_under(spot.item, canvas).ok_or(GONE)?;
        let keys = screen_keys(spot.item, canvas);
        let mut taken = taken_ids(self.project());
        let id = unique_id("screen", &mut taken);
        let item = Fields::new()
            .text("id", &id)
            .text("type", "clip")
            .text("media", &media.id)
            .number("start", spot.start)
            .number("duration", spot.item.duration)
            .when(is_video, |fields| fields.number("in", 0.0))
            .when(loops, |fields| fields.flag("loop", true))
            .value("transform", screen.into())
            .when(!keys.is_empty(), |fields| fields.value("keys", keys.into()));
        let mut ops = Vec::new();
        let track = self.free_below(&spot).unwrap_or_else(|| {
            let new = NewTrack {
                id: unique_id("screen-track", &mut taken),
                kind: TrackKind::Video,
                name: "Screen".to_owned(),
            };
            ops.push(new.at(spot.lane + 1));
            new.id
        });
        ops.push(item.insert_on(&track));
        Ok(Plan::new(ops, "Put footage in the device frame"))
    }

    fn free_below(&self, frame: &Spot) -> Option<Id> {
        let tracks = &self.project().tracks;
        let main = self.main_lane().unwrap_or(tracks.len());
        let mut below = tracks.get(frame.lane + 1..main)?.iter();
        let is_open = |track: &&Arc<Track>| {
            track.kind == TrackKind::Video
                && track.locked != Some(true)
                && is_free(track, frame.start, frame.item.duration)
        };
        below.find(is_open).map(|track| track.id.clone())
    }

    /// The footage back on the screen after the frame moved or changed its size.
    pub fn align_screen(&self, frame: &str) -> Planned {
        let spot = self.device_frame(frame)?;
        let clip = self.screen_clip(frame).ok_or(EMPTY)?;
        let set = aligned(spot.item, clip.item, &self.project().canvas).ok_or(EMPTY)?;
        let ops = vec![set.update(&clip.item.id)];
        let summary = "Fit footage to the device frame's screen";
        Ok(Plan::new(ops, summary))
    }
}

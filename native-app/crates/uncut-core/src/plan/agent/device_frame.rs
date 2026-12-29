use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::sync::Arc;

use serde_json::{Map, Value, json};
use uncut_compat::json::number;
use uncut_compat::number::{round, to_text};
use uncut_model::{Canvas, Id, Media, MediaKind, Object, Project, Track, TrackKind};

use super::{at_op, check_fields, optional_text, project_after, whole};
use crate::arrange::{taken_ids, unique_id};
use crate::builtin::DRAWN_COMPONENTS;

const NAME: &str = "insert_device_frame";
const COMPONENT: &str = "component.device-frame";
const FIELDS: [&str; 12] = [
    "op", "media", "device", "start", "duration", "in", "box", "frameId", "clipId", "color", "url",
    "hold",
];
/// The usual height, as a share of the canvas.
const TALL: f64 = 0.86;
/// The usual width of a browser, as a share of the canvas.
const WIDE: f64 = 0.8;

/// A frame of a phone or a browser, with footage on its screen.
struct Wanted<'a> {
    media: Option<&'a str>,
    device: &'a str,
    start: f64,
    duration: f64,
    from: f64,
    x: Option<f64>,
    y: Option<f64>,
    height: Option<f64>,
    frame_id: Option<&'a str>,
    clip_id: Option<&'a str>,
    color: Option<&'a str>,
    url: Option<&'a str>,
    is_held: bool,
}

/// Plain ops for each `insert_device_frame`, planned on the project as the ops before it leave it.
pub fn expand_device_frames(project: &Arc<Project>, ops: &[Value]) -> Result<Vec<Value>, String> {
    let mut expanded = Vec::with_capacity(ops.len());
    for (index, raw) in ops.iter().enumerate() {
        let op = raw.as_object();
        let Some(op) = op.filter(|op| op.get("op") == Some(&NAME.into())) else {
            expanded.push(raw.clone());
            continue;
        };
        let planned = read(op)
            .and_then(|wanted| wanted.plan(&project_after(project, &expanded)))
            .map_err(|why| at_op(index, NAME, why))?;
        expanded.extend(planned);
    }
    Ok(expanded)
}

fn read(op: &Object) -> Result<Wanted<'_>, String> {
    check_fields(op, &FIELDS)?;
    let media = optional_text(op, "media", "a media id")?;
    let device = match op.get("device") {
        None => "phone",
        Some(device) => device
            .as_str()
            .filter(|device| ["phone", "android", "browser"].contains(device))
            .ok_or("device must be phone, android or browser.")?,
    };
    let frames = |key: &str| match op.get(key) {
        None => Ok(None),
        Some(value) => whole(value)
            .map(Some)
            .ok_or_else(|| format!("{key} must be a whole number of frames.")),
    };
    let (start, duration, from) = (frames("start")?, frames("duration")?, frames("in")?);
    let frame_id = optional_text(op, "frameId", "a string")?;
    let clip_id = optional_text(op, "clipId", "a string")?;
    let color = optional_text(op, "color", "a string")?;
    let url = optional_text(op, "url", "a string")?;
    let place = op.get("box").map_or(Some(Map::new()), read_box);
    let place = place.ok_or("box takes numbers x, y and h (canvas pixels).")?;
    let side = |key: &str| place.get(key).and_then(Value::as_f64);
    if side("h").is_some_and(|height| height <= 0.0) {
        return Err("box.h must be more than 0 (the frame's height in canvas pixels).".to_owned());
    }
    let is_held = match op.get("hold") {
        None => false,
        Some(hold) => hold.as_bool().ok_or("hold must be true or false.")?,
    };
    if from.is_some_and(|from| from < 0.0) {
        return Err("in must be 0 or more (a frame of the media).".to_owned());
    }
    let span = start.zip(duration);
    let (start, duration) = span.ok_or("start and duration are required.")?;
    if start < 0.0 || duration < 1.0 {
        return Err("start must be 0 or more and duration at least 1 frame.".to_owned());
    }
    Ok(Wanted {
        media,
        device,
        start,
        duration,
        from: from.unwrap_or(0.0),
        x: side("x"),
        y: side("y"),
        height: side("h"),
        frame_id,
        clip_id,
        color: color.filter(|color| !color.is_empty()),
        url: url.filter(|url| !url.is_empty() && device == "browser"),
        is_held,
    })
}

fn read_box(place: &Value) -> Option<Object> {
    let place = place.as_object()?;
    let is_side = |(key, value): (&String, &Value)| {
        ["x", "y", "h"].contains(&key.as_str()) && value.is_number()
    };
    place.iter().all(is_side).then(|| place.clone())
}

impl Wanted<'_> {
    fn plan(&self, project: &Project) -> Result<Vec<Value>, String> {
        let media = self.footage(project)?;
        let mut taken = taken_ids(project);
        for id in [self.frame_id, self.clip_id].into_iter().flatten() {
            if taken.contains(id) {
                return Err(format!("id \"{id}\" is already used."));
            }
        }
        let frame_id = named(self.frame_id, "device", &mut taken);
        let clip_id = media.map(|_| named(self.clip_id, "screen", &mut taken));
        let area = self.area(&project.canvas);
        let mut frame = json!({
            "id": frame_id,
            "type": "component",
            "component": COMPONENT,
            "start": number(self.start),
            "duration": number(self.duration),
            "transform": sides(area),
            "props": { "device": self.device },
        });
        for (key, value) in [("color", self.color), ("url", self.url)] {
            if let Some(value) = value {
                frame["props"][key] = value.into();
            }
        }
        let main = project.tracks.iter().position(|track| track.is_main());
        let main = main.ok_or("This project has no main track.")?;
        let mut room = Room::new(
            project,
            main,
            self.start..=self.start + self.duration,
            taken,
        );
        let (Some(media), Some(clip_id)) = (media, clip_id) else {
            let track = match room.free.first() {
                Some(index) => project.tracks[*index].id.clone(),
                None => room.add(main, "Device"),
            };
            room.ops.push(insert(&track, frame));
            return Ok(room.ops);
        };
        let clip = self.clip(media, &clip_id, area)?;
        let (clip_track, frame_track) = match room.free.first().copied() {
            Some(index) => {
                let above = room.free.get(1).copied();
                let above = match above {
                    Some(above) => project.tracks[above].id.clone(),
                    None => room.add(index, "Device"),
                };
                (project.tracks[index].id.clone(), above)
            }
            None => (room.add(main, "Screen"), room.add(main, "Device")),
        };
        room.ops.push(insert(&clip_track, clip));
        room.ops.push(insert(&frame_track, frame));
        Ok(room.ops)
    }

    fn footage<'a>(&self, project: &'a Project) -> Result<Option<&'a Media>, String> {
        let Some(id) = self.media else {
            return Ok(None);
        };
        let media = project.media.iter().find(|media| media.id == id);
        let media = media.ok_or_else(|| format!("media \"{id}\" does not exist."))?;
        if media.kind == MediaKind::Audio {
            return Err(format!(
                "\"{id}\" is audio-only: a device frame needs video or an image."
            ));
        }
        Ok(Some(media))
    }

    /// In the middle of the canvas unless asked otherwise, in the shape of the device.
    fn area(&self, canvas: &Canvas) -> [f64; 4] {
        let size = &spec_of(self.device)["size"];
        let aspect = length(size, "width") / length(size, "height");
        let tall = canvas.height * TALL;
        let height = self.height.unwrap_or(match self.device {
            "browser" => (canvas.width * WIDE / aspect).min(tall),
            _ => tall,
        });
        let width = height * aspect;
        let x = self.x.unwrap_or((canvas.width - width) / 2.0);
        let y = self.y.unwrap_or((canvas.height - height) / 2.0);
        [x, y, width, height].map(round)
    }

    /// The footage on the screen of the frame, over and over when it's too short.
    fn clip(&self, media: &Media, id: &str, area: [f64; 4]) -> Result<Value, String> {
        let is_video = media.kind == MediaKind::Video;
        let length = media.probe.as_ref().and_then(|probe| probe.frames);
        let length = length.filter(|_| is_video);
        if let Some(length) = length.filter(|length| self.from >= *length) {
            return Err(format!(
                "in ({}) is past the end of \"{}\" ({} frames).",
                to_text(self.from),
                media.id,
                to_text(length)
            ));
        }
        let mut clip = json!({
            "id": id,
            "type": "clip",
            "media": media.id,
            "start": number(self.start),
            "duration": number(self.duration),
        });
        if is_video {
            clip["in"] = number(self.from);
        }
        if length.is_some_and(|length| self.from + self.duration > length) {
            clip[if self.is_held { "hold" } else { "loop" }] = true.into();
        }
        clip["transform"] = screen_of(self.device, area);
        Ok(clip)
    }
}

/// What the manifest says of a device.
fn spec_of(device: &str) -> &'static Value {
    let mut manifests = DRAWN_COMPONENTS.iter();
    let manifest = manifests.find(|manifest| manifest["id"] == COMPONENT);
    manifest.map_or(&Value::Null, |manifest| {
        &manifest["component"]["screens"][device]
    })
}

fn length(size: &Value, key: &str) -> f64 {
    size[key].as_f64().unwrap_or_default()
}

fn sides([x, y, w, h]: [f64; 4]) -> Value {
    json!({ "x": number(x), "y": number(y), "w": number(w), "h": number(h) })
}

/// Where the footage goes under a frame.
fn screen_of(device: &str, [x, y, w, h]: [f64; 4]) -> Value {
    let spec = spec_of(device);
    let across = w / length(&spec["size"], "width");
    let down = h / length(&spec["size"], "height");
    let screen = &spec["screen"];
    let area = [
        x + length(screen, "x") * across,
        y + length(screen, "y") * down,
        length(screen, "width") * across,
        length(screen, "height") * down,
    ];
    let mut transform = sides(area.map(round));
    transform["fit"] = "cover".into();
    let radius = round(length(screen, "radius") * across.min(down));
    if radius > 0.0 {
        transform["radius"] = number(radius);
    }
    transform
}

fn named(id: Option<&str>, base: &str, taken: &mut HashSet<Id>) -> Id {
    let Some(id) = id else {
        return unique_id(base, taken);
    };
    taken.insert(id.to_owned());
    id.to_owned()
}

fn insert(track: &str, item: Value) -> Value {
    json!({ "op": "insert_item", "track": track, "item": item })
}

/// The tracks between the texts and the main track.
struct Room {
    /// Those that are free all the while, the nearest to the main track first.
    free: Vec<usize>,
    names: HashSet<String>,
    taken: HashSet<Id>,
    ops: Vec<Value>,
}

impl Room {
    fn new(project: &Project, main: usize, span: RangeInclusive<f64>, taken: HashSet<Id>) -> Self {
        let above = &project.tracks[..main];
        let is_text = |track: &Arc<Track>| track.kind == TrackKind::Text;
        let first = above.iter().rposition(is_text).map_or(0, |text| text + 1);
        let is_free = |index: &usize| is_free(&above[*index], &span);
        Self {
            free: (first..main).rev().filter(is_free).collect(),
            names: project
                .tracks
                .iter()
                .map(|track| track.name.clone())
                .collect(),
            taken,
            ops: Vec::new(),
        }
    }

    fn add(&mut self, index: usize, base: &str) -> Id {
        let mut names = (1_u64..).map(|number| match number {
            1 => base.to_owned(),
            number => format!("{base} {number}"),
        });
        let name = names.find(|name| self.names.insert(name.clone()));
        let id = unique_id("overlay", &mut self.taken);
        self.ops.push(json!({
            "op": "add_track",
            "index": index,
            "track": { "id": id, "kind": "video", "name": name },
        }));
        id
    }
}

fn is_free(track: &Track, span: &RangeInclusive<f64>) -> bool {
    let is_clear = track.items.iter().all(|item| {
        let start = item.start.unwrap_or(0.0);
        start + item.duration <= *span.start() || *span.end() <= start
    });
    !track.locked.unwrap_or_default() && track.kind == TrackKind::Video && is_clear
}

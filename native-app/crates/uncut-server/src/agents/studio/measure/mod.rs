//! What the tool `measure` says, and the shakes that a run of frames is searched for.

mod colour;
mod jitter;
mod mix;
mod position;

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_agent::hosts::{Edit, Measuring, Region};
use uncut_compat::json::number;
use uncut_compat::number::round;
use uncut_core::Timeline;
use uncut_core::source::{media_of, seconds_at};
use uncut_media::Cancel;
use uncut_model::{Canvas, Frame, Id, Item, Media, Project, Track};

use self::colour::Colours;
pub(super) use self::jitter::{Motion, grey_of};
use super::Bench;
use super::frames::go_on;
use super::one_clip::colours_alone;

/// Enough for percentiles.
const COLOUR_WIDTH: f64 = 480.0;
/// A canvas pixel or two of a usual canvas.
const POSITION_WIDTH: f64 = 960.0;
/// Where in a clip it is read, away from the transitions at its ends.
const SAMPLES: [f64; 3] = [0.25, 0.5, 0.75];
const CLIPS_NOTE: &str = "Each clip is read alone from its media at 25, 50 and 75 % of its length, through its look and effect.color (overlays and other effects left out).";
const POSITION_NOTE: &str = "offset is the content's centre from the region's centre in canvas pixels: + is right and down, 0 is centred.";

pub fn measure(
    bench: &mut Bench,
    edit: &Edit,
    what: &Measuring,
    cancel: &Cancel,
) -> Result<Option<Value>, String> {
    match what {
        Measuring::Sound => mix::measure(bench, edit, cancel),
        Measuring::Colour { frames, clips } => {
            colours_of(bench, edit, frames, clips, cancel).map(Some)
        }
        Measuring::Position { frames, region } => {
            positions_of(bench, edit, frames, *region, cancel).map(Some)
        }
    }
}

fn tenths(value: f64) -> f64 {
    round(value * 10.0) / 10.0
}

fn hundredths(value: f64) -> f64 {
    round(value * 100.0) / 100.0
}

/// The fields of one object, then those of another.
fn joined(mut first: Value, second: Value) -> Value {
    if let (Value::Object(first), Value::Object(second)) = (&mut first, second) {
        first.extend(second);
    }
    first
}

fn size_within(width: f64, height: f64, widest: f64) -> (u32, u32) {
    let even = |length: f64| (round(length / 2.0) * 2.0).max(2.0);
    let shown = even(width.min(widest));
    (shown as u32, even(shown * height / width) as u32)
}

fn size_of(canvas: &Canvas, widest: f64) -> (u32, u32) {
    size_within(canvas.width, canvas.height, widest)
}

fn colours_of(
    bench: &mut Bench,
    edit: &Edit,
    frames: &[Frame],
    clips: &[Id],
    cancel: &Cancel,
) -> Result<Value, String> {
    let project = &edit.project;
    let mut answer = json!({ "directions": colour::DIRECTIONS });
    if !frames.is_empty() {
        let timeline = Arc::new(Timeline::new(project));
        let size = size_of(&project.canvas, COLOUR_WIDTH);
        let mut read = Vec::new();
        for frame in frames {
            go_on(cancel)?;
            let colours = Colours::of(&bench.grab(edit, &timeline, *frame, size)?);
            let seconds = number(hundredths(frame / project.canvas.fps));
            let place = json!({ "frame": number(*frame), "seconds": seconds });
            read.push(joined(place, colours.to_value()));
        }
        answer["frames"] = read.into();
    }
    if clips.is_empty() {
        return Ok(answer);
    }
    let mut read = Vec::new();
    for id in clips {
        let clip = Clip::find(project, id).ok_or_else(|| format!("{id} has no picture."))?;
        read.push((clip.name(), clip.colours(bench, edit, cancel)?));
    }
    let rows = clips.iter().zip(&read).map(|(id, (name, colours))| {
        let clip = json!({ "item": id, "name": name });
        joined(clip, colours.to_value())
    });
    answer["items"] = rows.collect();
    answer["note"] = CLIPS_NOTE.into();
    if let Some((first, rest)) = read.split_first().filter(|(_, rest)| !rest.is_empty()) {
        let matched = rest.iter().map(|other| colour::matching(first, other));
        answer["match"] = matched.collect();
    }
    Ok(answer)
}

struct Clip<'a> {
    track: &'a Track,
    index: usize,
    item: &'a Item,
    media: &'a Arc<Media>,
}

impl<'a> Clip<'a> {
    fn find(project: &'a Project, id: &str) -> Option<Self> {
        let found = |track: &'a Arc<Track>| {
            let index = track.items.iter().position(|item| item.id == id)?;
            Some((&**track, index))
        };
        let (track, index) = project.tracks.iter().find_map(found)?;
        let item = &track.items[index];
        let known = media_of(project, item)?;
        let media = project.media.iter().find(|media| media.id == known.id)?;
        Some(Self {
            track,
            index,
            item,
            media,
        })
    }

    fn name(&self) -> String {
        self.item.name.as_ref().unwrap_or(&self.media.name).clone()
    }

    fn colours(&self, bench: &mut Bench, edit: &Edit, cancel: &Cancel) -> Result<Colours, String> {
        let canvas = &edit.project.canvas;
        let probe = self.media.probe.as_ref();
        let size = probe.and_then(|probe| probe.width.zip(probe.height));
        let (width, height) = size.unwrap_or((canvas.width, canvas.height));
        let alone = colours_alone(edit, self.item, self.media, (width as u32, height as u32));
        let timeline = Arc::new(Timeline::new(&alone.project));
        let shown = size_within(width, height, COLOUR_WIDTH);
        let mut read = Vec::new();
        for share in SAMPLES {
            go_on(cancel)?;
            let local = (self.item.duration * share).floor();
            let seconds = seconds_at(&edit.project, self.track, self.index, local);
            let frame = seconds * canvas.fps;
            read.push(Colours::of(&bench.grab(&alone, &timeline, frame, shown)?));
        }
        Ok(Colours::merged(read))
    }
}

fn positions_of(
    bench: &mut Bench,
    edit: &Edit,
    frames: &[Frame],
    region: Region,
    cancel: &Cancel,
) -> Result<Value, String> {
    let canvas = &edit.project.canvas;
    let timeline = Arc::new(Timeline::new(&edit.project));
    let size = size_of(canvas, POSITION_WIDTH);
    let scale = canvas.width / f64::from(size.0);
    let mut read = Vec::new();
    for frame in frames {
        go_on(cancel)?;
        let picture = bench.grab(edit, &timeline, *frame, size)?;
        let found = position::read(&picture, region, scale);
        read.push(joined(json!({ "frame": number(*frame) }), found));
    }
    Ok(json!({
        "region": {
            "x": number(region.x), "y": number(region.y),
            "width": number(region.width), "height": number(region.height),
        },
        "note": POSITION_NOTE,
        "frames": read,
    }))
}

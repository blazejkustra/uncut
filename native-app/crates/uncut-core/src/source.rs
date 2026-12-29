//! Which moment of its media an item shows.

use std::collections::HashMap;

use uncut_compat::number::round;
use uncut_model::{Frame, Item, ItemType, Media, MediaKind, Project, TimedModule, Track};

use crate::span::transitions_at;

/// The step of the ends of a reversed copy, in seconds: small trims then keep the copy.
const REVERSED_STEP: f64 = 2.0;

/// The part of a media, [from, to), that a reversed clip's copy holds, played backwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReversedRange {
    pub from: Frame,
    pub to: Frame,
}

pub fn media_of<'a>(project: &'a Project, item: &Item) -> Option<&'a Media> {
    let id = item.media.as_deref()?;
    let media = project.media.iter().find(|media| media.id == id)?;
    Some(media)
}

/// The media of a project by their ids, for when many items ask.
#[derive(Debug)]
pub(crate) struct MediaById<'a>(HashMap<&'a str, &'a Media>);

impl<'a> MediaById<'a> {
    pub fn new(project: &'a Project) -> Self {
        let media = project.media.iter();
        Self(media.map(|media| (media.id.as_str(), &**media)).collect())
    }

    pub fn of(&self, item: &Item) -> Option<&'a Media> {
        self.0.get(item.media.as_deref()?).copied()
    }
}

/// How many frames of an item fit into `span` frames of its media at a speed. The division alone can
/// come out a frame off.
pub(crate) fn whole_frames_in(span: Frame, speed: f64) -> Frame {
    let mut frames = (span / speed).floor();
    while frames > 0.0 && frames * speed > span {
        frames -= 1.0;
    }
    if (frames + 1.0) * speed <= span {
        frames += 1.0;
    }
    frames
}

/// What an item's media has to give. None when it never runs out: a still, a loop, a held clip, and
/// a media of unknown length.
pub(crate) struct Stock(Option<Frame>);

impl Stock {
    pub fn of(project: &Project, item: &Item) -> Self {
        let media = media_of(project, item).filter(|_| item.loops != Some(true) && !item.is_held());
        let media = media.filter(|media| media.kind != MediaKind::Image);
        Self(media.and_then(known_length))
    }

    /// The longest an item plays from a frame of its media.
    pub fn most(&self, from: Frame, speed: f64) -> Frame {
        self.0.map_or(f64::INFINITY, |length| {
            whole_frames_in(f64::max(0.0, length - from), speed)
        })
    }

    /// The speed, or the one at which all of a tiny media lasts a frame.
    pub fn fastest(&self, speed: f64) -> f64 {
        self.0.map_or(speed, |length| f64::min(speed, length))
    }

    /// The in point and the length within the media. Where not even a frame is left, it starts
    /// earlier.
    pub fn fit(&self, from: Frame, speed: f64, duration: Frame) -> (Frame, Frame) {
        let most = self.most(from, speed);
        if most >= 1.0 {
            return (from, f64::min(duration, most));
        }
        let length = self.0.unwrap_or(from);
        (f64::max(0.0, (length - speed).floor()), 1.0)
    }
}

/// How long a media is. None when nobody knows.
pub fn known_length(media: &Media) -> Option<Frame> {
    let frames = media.probe.as_ref()?.frames;
    frames.filter(|frames| *frames > 0.0)
}

fn length_of(project: &Project, item: &Item) -> Option<Frame> {
    known_length(media_of(project, item)?)
}

fn is_reversed(item: &Item) -> bool {
    item.reverse == Some(true) && item.item_type == ItemType::Clip
}

/// Where in its media an item of a track is, in seconds, `local` frames after its start. A reversed
/// clip reads its reversed copy, so its seconds count from the start of that. Those of a reversed
/// sound count from the end of its media.
pub fn seconds_at(project: &Project, track: &Track, index: usize, local: Frame) -> f64 {
    let item = &track.items[index];
    let frames = item.in_frame.unwrap_or(0.0) + item.source_frames(local);
    let shown = match length_of(project, item) {
        Some(length) if is_reversed(item) => {
            let copy = reversed_range_within(length, project.canvas.fps, track, index);
            frames + copy.to - length
        }
        Some(length) if frames >= length && item.loops == Some(true) => frames % length,
        Some(length) if frames >= length && item.hold == Some(true) => length - 1.0,
        _ => frames,
    };
    shown / project.canvas.fps
}

/// The second of its recording that an item plays, also where it plays backwards.
pub(crate) fn recorded_at(project: &Project, track: &Track, index: usize, local: Frame) -> f64 {
    let item = &track.items[index];
    match length_of(project, item).filter(|_| item.is_reversed()) {
        Some(length) => {
            let played = item.in_frame.unwrap_or(0.0) + item.source_frames(local);
            (length - played).max(0.0) / project.canvas.fps
        }
        None => seconds_at(project, track, index, local),
    }
}

/// The part of its media a reversed clip needs. None for a clip that plays forwards or whose media
/// has no known length.
pub fn reversed_range(project: &Project, track: &Track, index: usize) -> Option<ReversedRange> {
    let item = &track.items[index];
    let length = length_of(project, item).filter(|_| is_reversed(item))?;
    Some(reversed_range_within(
        length,
        project.canvas.fps,
        track,
        index,
    ))
}

/// The clip's own part and what its transitions play beyond its ends, in whole steps.
fn reversed_range_within(length: Frame, fps: f64, track: &Track, index: usize) -> ReversedRange {
    let item = &track.items[index];
    let (into, out) = transitions_at(track, index);
    let half = |transition: Option<&TimedModule>| {
        transition.map_or(0.0, |transition| transition.duration / 2.0)
    };
    let step = round(REVERSED_STEP * fps).max(1.0);
    let end = length - item.in_frame.unwrap_or(0.0);
    let first = end - item.source_frames(item.duration + half(out));
    let last = end - item.source_frames(-half(into));
    ReversedRange {
        from: ((first / step).floor() * step).max(0.0),
        to: ((last / step).ceil() * step).min(length),
    }
}

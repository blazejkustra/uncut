//! Which moment of its media an item shows.

use uncut_compat::number::round;
use uncut_model::{Frame, Item, ItemType, Media, Project, TimedModule, Track};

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

fn length_of(project: &Project, item: &Item) -> Option<Frame> {
    let probe = media_of(project, item)?.probe.as_ref()?;
    probe.frames.filter(|frames| *frames > 0.0)
}

fn is_reversed(item: &Item) -> bool {
    item.reverse == Some(true) && item.item_type == ItemType::Clip
}

/// Where in its media an item of a track is, in seconds, `local` frames after its start. A reversed
/// clip reads its reversed copy, so its seconds count from the start of that.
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

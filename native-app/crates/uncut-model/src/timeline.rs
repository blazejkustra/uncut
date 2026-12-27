//! Where items are, and the rules of the timeline that need no installed modules.

use std::fmt::{self, Display};
use std::sync::Arc;

use rustc_hash::FxHashMap;
use uncut_compat::number;

use crate::problem::Problem;
use crate::project::{Frame, Item, ItemType, Media, MediaKind, Project, Track, TrackKind};
use crate::transition::overlaps;

/// How far a ramped clip may run past its media: its span is a sum with a rounding error.
const RAMP_SLACK: f64 = 1e-6;

/// Whether an item of this type may be on this track. The main track takes any picture.
pub fn fits_track(item_type: ItemType, track: &Track) -> bool {
    use ItemType::{Audio, Captions, Clip, Component, Graphic, Sequence, Text};
    if track.is_main() {
        return !matches!(item_type, Captions | Audio);
    }
    match item_type {
        Clip | Component | Graphic => track.kind == TrackKind::Video,
        Text | Captions => track.kind == TrackKind::Text,
        Audio => track.kind == TrackKind::Audio,
        Sequence => false,
    }
}

/// The empty frames before a main-track item.
pub fn gap_of(item: &Item) -> Frame {
    item.gap.filter(|gap| *gap > 0.0).unwrap_or(0.0)
}

/// Where each item of the main track starts: in order, each after its gap.
pub fn main_starts(items: &[Arc<Item>]) -> Vec<Frame> {
    let mut end = 0.0;
    items
        .iter()
        .map(|item| {
            let start = end + gap_of(item);
            end = start + item.duration;
            start
        })
        .collect()
}

/// Where the main track ends, 0 without items.
pub fn main_end(project: &Project) -> Frame {
    let Some(main) = project.main_track() else {
        return 0.0;
    };
    let last_start = main_starts(&main.items).last().copied();
    let last = main.items.last();
    last_start
        .zip(last)
        .map_or(0.0, |(start, item)| start + item.duration)
}

/// Where items start, by id.
pub type Starts<'a> = FxHashMap<&'a str, Frame>;

/// Where every item starts.
pub fn resolve_starts(tracks: &[Arc<Track>]) -> Starts<'_> {
    let count = tracks.iter().map(|track| track.items.len()).sum();
    let mut starts = Starts::with_capacity_and_hasher(count, Default::default());
    for track in tracks {
        if track.is_main() {
            let ids = track.items.iter().map(|item| item.id.as_str());
            starts.extend(ids.zip(main_starts(&track.items)));
        } else {
            for item in &track.items {
                starts.insert(item.id.as_str(), item.start.unwrap_or(0.0));
            }
        }
    }
    starts
}

/// Where the last item ends, 0 without items. Captions don't count: they play over speech only.
pub fn project_duration(tracks: &[Arc<Track>]) -> Frame {
    let starts = resolve_starts(tracks);
    tracks
        .iter()
        .flat_map(|track| &track.items)
        .filter(|item| item.item_type != ItemType::Captions)
        .map(|item| starts[item.id.as_str()] + item.duration)
        .fold(0.0, f64::max)
}

/// What is wrong with the timeline itself.
pub fn timeline_problems(project: &Project) -> Vec<Problem> {
    let media = project
        .media
        .iter()
        .map(|media| (media.id.as_str(), media.as_ref()))
        .collect();
    let mut rules = Rules {
        media,
        problems: Vec::new(),
    };
    let starts = resolve_starts(&project.tracks);
    for track in &project.tracks {
        for (index, item) in track.items.iter().enumerate() {
            let path = ItemPath { track, item };
            rules.check_place(track, item, path);
            rules.check_media(item, path);
            rules.check_lengths(item, path);
            rules.check_transition(track, index, path);
        }
        if !track.is_main() {
            rules.check_overlaps(track, &starts);
        }
    }
    rules.problems
}

/// Where an item is in the project. Written out only for a problem: a drag checks every item on every
/// move of the pointer.
#[derive(Clone, Copy)]
struct ItemPath<'a> {
    track: &'a Track,
    item: &'a Item,
}

impl Display for ItemPath<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "/tracks/{}/items/{}", self.track.id, self.item.id)
    }
}

struct Rules<'a> {
    media: FxHashMap<&'a str, &'a Media>,
    problems: Vec<Problem>,
}

impl Rules<'_> {
    fn add(&mut self, code: &'static str, path: impl Display, message: impl Into<String>) {
        self.problems
            .push(Problem::new(code, path.to_string(), message));
    }

    fn check_place(&mut self, track: &Track, item: &Item, path: ItemPath) {
        if !fits_track(item.item_type, track) {
            let item_type = item.item_type;
            let place = if track.is_main() {
                "the main track".to_string()
            } else {
                format!("a {} track", track.kind)
            };
            self.add(
                "item-track-kind",
                path,
                format!("a {item_type} item can't go on {place}"),
            );
        }
        if track.is_main() {
            if item.start.is_some() {
                self.add(
                    "main-item-start",
                    path,
                    "main-track items are placed by their order and gap, and must not have a start",
                );
            }
            return;
        }
        if item.gap.is_some() {
            self.add(
                "gap-track",
                path,
                "only main-track items have a gap (free items carry a start)",
            );
        }
        if item.start.is_none() {
            self.add(
                "missing-start",
                path,
                "items on free tracks need a start frame",
            );
        }
    }

    fn check_media(&mut self, item: &Item, path: ItemPath) {
        for source in item.captioned_media() {
            if item.source.as_deref() != Some(source) && !self.media.contains_key(source) {
                let problem = format!("media \"{source}\" does not exist");
                self.add("unknown-media", path, problem);
            }
        }
        let id = match item.item_type {
            ItemType::Captions => &item.source,
            _ => &item.media,
        };
        let Some(id) = id else { return };
        let Some(media) = self.media.get(id.as_str()).copied() else {
            self.add(
                "unknown-media",
                path,
                format!("media \"{id}\" does not exist"),
            );
            return;
        };
        let needs_sound = matches!(item.item_type, ItemType::Audio | ItemType::Captions);
        if needs_sound && !has_sound(media) {
            self.add("media-kind", path, format!("\"{id}\" has no audio"));
        }
        if !needs_sound && media.kind == MediaKind::Audio {
            self.add("media-kind", path, format!("\"{id}\" is audio-only"));
        }
        self.check_media_range(item, media, path);
        self.check_speed(item, media, path);
    }

    fn check_media_range(&mut self, item: &Item, media: &Media, path: ItemPath) {
        if media.kind == MediaKind::Image
            || item.item_type == ItemType::Captions
            || item.loops == Some(true)
            || item.is_held()
        {
            return;
        }
        let Some(frames) = frames_of(media) else {
            return;
        };
        let is_ramped = item.speed_curve().is_some();
        let used = item.in_frame.unwrap_or(0.0) + item.source_span();
        if used <= frames + if is_ramped { RAMP_SLACK } else { 0.0 } {
            return;
        }
        let used = if is_ramped {
            number::round(used * 100.0) / 100.0
        } else {
            used
        };
        self.add(
            "media-range",
            path,
            format!(
                "uses frames up to {} but \"{}\" has {}",
                number::to_text(used),
                media.id,
                number::to_text(frames)
            ),
        );
    }

    fn check_speed(&mut self, item: &Item, media: &Media, path: ItemPath) {
        let is_reversed = item.is_reversed();
        let is_sound = item.item_type == ItemType::Audio;
        let is_video = item.item_type == ItemType::Clip && media.kind == MediaKind::Video;
        let plays_through =
            (is_video || is_sound) && item.loops != Some(true) && item.hold != Some(true);
        if (is_reversed || item.speed_curve().is_some()) && !plays_through {
            let what = if is_reversed {
                "reverse"
            } else {
                "a speed ramp"
            };
            let player = if is_sound { "sound" } else { "video clip" };
            self.add(
                "speed-ramp",
                path,
                format!("{what} needs a {player} that doesn't loop or hold"),
            );
        }
        if is_reversed && frames_of(media).is_none() {
            let id = &media.id;
            self.add(
                "speed-ramp",
                path,
                format!("reverse needs the length of \"{id}\""),
            );
        }
    }

    fn check_lengths(&mut self, item: &Item, path: ItemPath) {
        for (slot, animation) in item.animation.iter().flatten() {
            if animation.duration > item.duration {
                self.add(
                    "animation-too-long",
                    format_args!("{path}/animation/{slot}"),
                    format!("{slot} animation is longer than the item"),
                );
            }
        }
        let gain_keys = item.gain_keys.iter().flatten().map(|key| key.frame);
        self.check_key_frames(item, gain_keys, path, "gainKeys");
        let keys = item.keys.iter().flatten().map(|key| key.frame);
        self.check_key_frames(item, keys, path, "keys");
        if item.fade_in.unwrap_or(0.0) + item.fade_out.unwrap_or(0.0) > item.duration {
            self.add("fade-too-long", path, "fades are longer than the item");
        }
    }

    fn check_key_frames(
        &mut self,
        item: &Item,
        frames: impl Iterator<Item = Frame>,
        path: ItemPath,
        list: &str,
    ) {
        for frame in frames.filter(|frame| *frame > item.duration) {
            self.add(
                "key-range",
                format_args!("{path}/{list}"),
                format!(
                    "key at {} is past the item's end ({})",
                    number::to_text(frame),
                    number::to_text(item.duration)
                ),
            );
        }
    }

    fn check_transition(&mut self, track: &Track, index: usize, path: ItemPath) {
        let item = &track.items[index];
        let Some(transition) = &item.transition_in else {
            return;
        };
        if !track.is_main() {
            self.add(
                "transition-track",
                path,
                "transitions only go between items on the main track",
            );
            return;
        }
        let Some(previous) = index.checked_sub(1).map(|index| &track.items[index]) else {
            self.add(
                "transition-first",
                path,
                "the first main-track item has nothing to transition from",
            );
            return;
        };
        if gap_of(item) > 0.0 {
            self.add(
                "transition-gap",
                path,
                "a transition can't cross a gap: the item must follow the one before it",
            );
            return;
        }
        let frames = transition.duration;
        if frames > previous.duration.min(item.duration) / 2.0 {
            self.add(
                "transition-too-long",
                path,
                format!(
                    "a {}-frame transition needs both items to be at least {} frames",
                    number::to_text(frames),
                    number::to_text(frames * 2.0)
                ),
            );
        }
        if overlaps(&transition.module) {
            self.check_handles(
                previous,
                item,
                (frames / 2.0).ceil(),
                &transition.module,
                path,
            );
        }
    }

    /// Both clips play past the cut, so their media must have frames there.
    fn check_handles(
        &mut self,
        previous: &Item,
        item: &Item,
        needed: Frame,
        module: &str,
        path: ItemPath,
    ) {
        let frames = number::to_text(needed);
        if let Some(media) = self.video_of(item)
            && item.in_frame.unwrap_or(0.0) < needed
        {
            self.add(
                "transition-handles",
                path,
                format!(
                    "needs {frames} frames of \"{}\" before its in-point for the {module}",
                    media.id
                ),
            );
        }
        if let Some(media) = self.video_of(previous)
            && let Some(length) = frames_of(media)
            && previous.in_frame.unwrap_or(0.0) + previous.duration + needed > length
        {
            self.add(
                "transition-handles",
                path,
                format!(
                    "\"{}\" needs {frames} frames of \"{}\" after its out-point for the {module}",
                    previous.id, media.id
                ),
            );
        }
    }

    fn video_of(&self, item: &Item) -> Option<&Media> {
        let media = self.media.get(item.media.as_deref()?).copied()?;
        (media.kind == MediaKind::Video).then_some(media)
    }

    fn check_overlaps(&mut self, track: &Track, starts: &Starts) {
        let placed = track
            .items
            .iter()
            .map(|item| (starts[item.id.as_str()], item));
        let mut sorted: Vec<_> = placed.collect();
        sorted.sort_by(|(one, _), (other, _)| one.total_cmp(other));
        for pair in sorted.windows(2) {
            let ((first_start, first), (second_start, second)) = (pair[0], pair[1]);
            if second_start < first_start + first.duration {
                let path = ItemPath {
                    track,
                    item: second,
                };
                self.add(
                    "overlap",
                    path,
                    format!(
                        "\"{}\" overlaps \"{}\" on track \"{}\"",
                        second.id, first.id, track.id
                    ),
                );
            }
        }
    }
}

fn frames_of(media: &Media) -> Option<Frame> {
    media.probe.as_ref()?.frames.filter(|frames| *frames > 0.0)
}

fn has_sound(media: &Media) -> bool {
    let probe = media.probe.as_ref();
    media.kind == MediaKind::Audio || probe.is_some_and(|probe| probe.has_audio == Some(true))
}

use std::collections::HashSet;

use uncut_compat::number::round;
use uncut_model::timeline::main_starts;
use uncut_model::{Frame, Id, Item, ItemType, Media, MediaKind, Op, Project, Track, TrackKind};

use super::fields::Fields;
use super::lanes::Lanes;
use super::room::{Busy, slot_at};
use super::{Planned, drop_transitions};
use crate::source::known_length;

/// How long a picture lasts on the timeline unless the settings say otherwise.
pub const IMAGE_SECONDS: f64 = 5.0;

/// Where media go on the timeline.
#[derive(Clone, Copy, Debug)]
pub struct PlaceAt<'a> {
    pub frame: Frame,
    /// The track they are dropped on. Media it can't hold go where they would without it.
    pub track: Option<&'a str>,
    pub image_seconds: f64,
    /// Only a part of the file.
    pub part: Option<MediaPart>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MediaPart {
    pub from: Frame,
    pub frames: Frame,
}

impl PlaceAt<'_> {
    pub fn frame(frame: Frame) -> Self {
        Self {
            frame,
            track: None,
            image_seconds: IMAGE_SECONDS,
            part: None,
        }
    }
}

/// The ops that insert media, and where each lands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaPlacement {
    pub ops: Vec<Op>,
    pub placed: Vec<PlacedItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedItem {
    pub item: Id,
    pub track: Id,
    pub start: Frame,
}

/// What a media becomes on a track of this kind. A video on an audio track is its sound.
pub fn item_type_for(media: &Media, kind: TrackKind) -> Option<ItemType> {
    let has_sound = || {
        media
            .probe
            .as_ref()
            .is_some_and(|probe| probe.has_audio == Some(true))
    };
    match (kind, media.kind) {
        (TrackKind::Video, MediaKind::Audio) | (TrackKind::Text, _) => None,
        (TrackKind::Video, _) => Some(ItemType::Clip),
        (TrackKind::Audio, MediaKind::Audio) => Some(ItemType::Audio),
        (TrackKind::Audio, MediaKind::Video) if has_sound() => Some(ItemType::Audio),
        (TrackKind::Audio, _) => None,
    }
}

/// The length a media gets on the timeline. None when nobody knows how long it is.
pub fn placed_length(media: &Media, fps: f64, image_seconds: f64) -> Option<Frame> {
    if media.kind == MediaKind::Image {
        return Some(round(image_seconds * fps).max(1.0));
    }
    known_length(media).map(f64::floor)
}

/// Puts media on the timeline one after another from a frame on. On the track asked for they take
/// the slot or the free place nearest to there. Without one a sound goes on the first audio track
/// with room, a picture on the main track when that is empty, else on the nearest one above it with
/// room, and a new track is made when there is none. `taken`: every id in use, which gets the new
/// ones.
pub fn place_media(
    project: &Project,
    media: &[&Media],
    at: PlaceAt,
    taken: &mut HashSet<Id>,
) -> Planned<MediaPlacement> {
    let mut placing = Placing {
        lanes: Lanes::new(&project.tracks),
        cursor: at.frame.floor().max(0.0),
        main_index: None,
        answer: MediaPlacement::default(),
        taken,
    };
    let target = at
        .track
        .and_then(|track| project.tracks.iter().find(|other| other.id == track));
    if let Some(track) = target.filter(|track| track.locked == Some(true)) {
        return Err(format!(
            "The {} track is locked. Unlock it to add to it.",
            track.name
        ));
    }
    for media in media {
        let length = match at.part {
            Some(part) => Some(part.frames).filter(|frames| *frames != 0.0),
            None => placed_length(media, project.canvas.fps, at.image_seconds),
        };
        let length = length.filter(|length| *length != 0.0).ok_or_else(|| {
            format!(
                "{} has no known length, so it can't go on the timeline.",
                media.name
            )
        })?;
        let from = at.part.map_or(0.0, |part| part.from);
        placing.place(media, target.map(|track| &**track), from, length);
    }
    Ok(placing.answer)
}

struct Placing<'a> {
    lanes: Lanes,
    cursor: Frame,
    /// Where the next clip goes on the main track, once one went there.
    main_index: Option<usize>,
    answer: MediaPlacement,
    taken: &'a mut HashSet<Id>,
}

impl Placing<'_> {
    fn place(&mut self, media: &Media, target: Option<&Track>, from: Frame, length: Frame) {
        let wanted = target.and_then(|track| Some((track, item_type_for(media, track.kind)?)));
        let (track, item_type) = match wanted {
            Some((track, item_type)) => (track.id.clone(), item_type),
            None if media.kind == MediaKind::Audio => {
                (self.track_for(TrackKind::Audio, length), ItemType::Audio)
            }
            None => (self.track_for(TrackKind::Video, length), ItemType::Clip),
        };
        let base = match item_type {
            ItemType::Audio => "audio",
            _ => "clip",
        };
        let id = crate::arrange::unique_id(base, self.taken);
        let item = Item {
            media: Some(media.id.clone()),
            in_frame: (media.kind != MediaKind::Image).then_some(from),
            ..Item::new(id.clone(), item_type, length)
        };
        let is_main = self.lanes.find(&track).is_some_and(|track| track.is_main());
        let start = if is_main {
            self.insert_on_main(&track, item)
        } else {
            self.insert_beside(&track, item)
        };
        self.cursor = start + length;
        self.answer.placed.push(PlacedItem {
            item: id,
            track,
            start,
        });
    }

    fn track_for(&mut self, kind: TrackKind, length: Frame) -> Id {
        let main = self.lanes.empty_main();
        let main = main.filter(|_| kind == TrackKind::Video);
        let free = main.or_else(|| self.lanes.free(kind, self.cursor, length));
        if let Some(track) = free {
            return track.id.clone();
        }
        let (op, id) = self.lanes.add(kind, self.taken);
        self.answer.ops.push(op);
        id
    }

    fn insert_on_main(&mut self, track: &str, item: Item) -> Frame {
        let items = self.lanes.find(track).map(|track| track.items.clone());
        let items = items.unwrap_or_default();
        let nearest = || slot_at(&items, self.cursor + 0.5);
        let index = self.main_index.unwrap_or_else(nearest);
        self.main_index = Some(index + 1);
        let start = index.checked_sub(1).map_or(0.0, |before| {
            main_starts(&items)[before] + items[before].duration
        });
        let pushed = items.get(index).map(|item| &**item);
        let ops = &mut self.answer.ops;
        ops.extend(drop_transitions(pushed));
        ops.push(media_fields(&item).insert_at(track, index));
        self.lanes.put(track, Some(index), item);
        start
    }

    fn insert_beside(&mut self, track: &str, item: Item) -> Frame {
        let busy = self.lanes.find(track).map(|track| Busy::new(track, None));
        let start = busy
            .unwrap_or_default()
            .nearest_free(self.cursor, item.duration);
        let op = media_fields(&item).number("start", start).insert_on(track);
        self.answer.ops.push(op);
        let item = Item {
            start: Some(start),
            ..item
        };
        self.lanes.put(track, None, item);
        start
    }
}

fn media_fields(item: &Item) -> Fields {
    Fields::new()
        .text("id", &item.id)
        .text("type", item.item_type.as_str())
        .text("media", item.media.as_deref().unwrap_or_default())
        .when(item.in_frame.is_some(), |fields| {
            fields.number("in", item.in_frame.unwrap_or_default())
        })
        .number("duration", item.duration)
}

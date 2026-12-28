use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use serde_json::Value;
use uncut_compat::json;
use uncut_model::{
    Frame, Id, Item, ItemType, MediaKind, Object, Project, Track, TrackKind, Transform,
};

use crate::captions::{Cards, ShownCards, cards_at};
use crate::clip_box::{ClipBox, Size};
use crate::component::{SOLID, component_box};
use crate::effects::{pulse_of, takes_effects};
use crate::layout::Layout;
use crate::moves::{BlendedEnds, Motion, moves_at};
use crate::nesting::flatten_sequences;
use crate::sound::{Audible, DuckCurve, Sounds};
use crate::source::{media_of, seconds_at};
use crate::span::Span;
use crate::transition::{TransitionEffect, dip_colour};

/// Something that shows at a frame.
#[derive(Clone, Debug)]
pub struct Visual {
    /// An item of the project, else a caption card or the colour of a dip.
    pub item: Arc<Item>,
    pub track: Arc<Track>,
    /// Frames from the item's start. Negative during a transition into it.
    pub local: Frame,
    /// Seconds in its media, or in the reversed copy of it. 0 without a media.
    pub source: f64,
    /// Everything that fades it, but the fade of its motion.
    pub opacity: f64,
    pub motion: Motion,
    /// What the transitions at its cuts do to it.
    pub cut: TransitionEffect,
    /// Of clips and drawn components, already moved and zoomed by the cut.
    pub clip_box: Option<ClipBox>,
}

/// An item and the frames it's drawn or heard over, those of the transitions at its ends included.
#[derive(Clone, Debug)]
pub struct Playing {
    pub item: Arc<Item>,
    pub track: Arc<Track>,
    pub frames: Range<Frame>,
}

/// A project that doesn't change, its sequences played out, prepared to be asked for one frame after another.
#[derive(Debug)]
pub struct Timeline {
    source: Arc<Project>,
    project: Arc<Project>,
    layout: Layout,
    /// Of every track.
    lanes: Vec<Lane>,
    pub(crate) sounds: Sounds,
}

/// What shows on a track.
#[derive(Debug, Default)]
struct Lane {
    /// By item. None for captions, which show their cards.
    spans: Vec<Option<Span>>,
    /// By item. Made when a frame first needs them.
    cards: Vec<OnceLock<Vec<ShownCards>>>,
    dips: Vec<Dip>,
}

/// The colour over a cut: opaque on the cut, gone half the transition before and after it.
#[derive(Debug)]
struct Dip {
    item: Arc<Item>,
    cut: Frame,
}

impl Timeline {
    pub fn new(source: &Arc<Project>) -> Self {
        let project = flatten_sequences(source).unwrap_or_else(|_| Arc::clone(source));
        let layout = Layout::new(&project.tracks);
        let tracks = project.tracks.iter().enumerate();
        let lanes = tracks.map(|(index, track)| Lane::new(track, layout.starts(index)));
        Self {
            lanes: lanes.collect(),
            sounds: Sounds::new(&project, &layout),
            layout,
            source: Arc::clone(source),
            project,
        }
    }

    /// The project as it is edited, with its sequences.
    pub fn source(&self) -> &Arc<Project> {
        &self.source
    }

    /// Without sequences: what they play is on its tracks.
    pub fn project(&self) -> &Arc<Project> {
        &self.project
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// What shows at a frame, the lowest first. The frame may lie between two.
    pub fn visuals_at(&self, frame: Frame) -> Vec<Visual> {
        let mut visuals = Vec::new();
        for (track, lane) in self.project.tracks.iter().zip(&self.lanes).rev() {
            for (index, span) in lane.spans.iter().enumerate() {
                match span {
                    Some(span) if span.contains(frame) => {
                        visuals.push(self.item_at(track, index, span, frame));
                    }
                    Some(_) => {}
                    None => visuals.extend(self.cards_at(track, lane, index, frame)),
                }
            }
            visuals.extend(lane.dips.iter().filter_map(|dip| dip.at(track, frame)));
        }
        visuals
    }

    /// What sounds at a frame, in track order, with what is muted. `ducking` is by track.
    pub fn audible_at(&self, frame: Frame, ducking: &HashMap<Id, DuckCurve>) -> Vec<Audible> {
        self.sounds.audible_at(&self.project, frame, ducking)
    }

    /// The factors on the left and right samples of an item with everything between its media and
    /// the limiter: its own volume, that of its track, ducking, pan and the master volume.
    pub fn output_gains(&self, track: usize, item: usize, local: Frame, duck_db: f64) -> [f64; 2] {
        self.sounds
            .output_gains(&self.project, (track, item), local, duck_db)
    }

    /// The items drawn or heard anywhere in the range, by when they begin.
    pub fn items_in(&self, frames: Range<Frame>) -> Vec<Playing> {
        let mut playing = Vec::new();
        for (index, (track, lane)) in self.project.tracks.iter().zip(&self.lanes).enumerate() {
            for (place, item) in track.items.iter().enumerate() {
                let drawn = lane.frames_drawn(place, item);
                let heard = self.sounds.frames_heard(index, place);
                let Some(own) = joined(drawn, heard) else {
                    continue;
                };
                if own.start < frames.end && frames.start < own.end {
                    playing.push(Playing {
                        item: Arc::clone(item),
                        track: Arc::clone(track),
                        frames: own,
                    });
                }
            }
        }
        playing.sort_by(|a, b| a.frames.start.total_cmp(&b.frames.start));
        playing
    }

    fn item_at(&self, track: &Arc<Track>, index: usize, span: &Span, frame: Frame) -> Visual {
        let project = &self.project;
        let item = &track.items[index];
        let local = frame - span.start;
        let cut = span.transition_at(frame, &project.canvas);
        let blended = BlendedEnds {
            start: span.blends_in,
            end: span.blends_out,
        };
        let (faded, motion) = moves_at(item, local, &project.canvas, blended);
        let clip_box = box_of(project, item, local).map(|own| own.with_transition(&cut));
        let own_opacity = match item.item_type {
            ItemType::Graphic => graphic_opacity(item),
            _ => clip_box.map_or(1.0, |clip_box| clip_box.opacity),
        };
        let has_media = item.media.as_ref().is_some_and(|media| !media.is_empty());
        Visual {
            item: Arc::clone(item),
            track: Arc::clone(track),
            local,
            source: if has_media {
                seconds_at(project, track, index, local)
            } else {
                0.0
            },
            opacity: cut.opacity * faded * own_opacity,
            motion,
            cut,
            clip_box,
        }
    }

    fn cards_at(&self, track: &Arc<Track>, lane: &Lane, index: usize, frame: Frame) -> Vec<Visual> {
        let item = &track.items[index];
        let shown = lane.cards[index].get_or_init(|| Cards::shown(&self.project, item));
        let cards = cards_at(&self.project, item, shown, frame).into_iter();
        let visual = |(card, motion): (Item, _)| {
            let start = card.start.unwrap_or(0.0);
            Visual {
                motion,
                ..Visual::still(Arc::new(card), track, frame - start, 1.0)
            }
        };
        cards.map(visual).collect()
    }
}

impl Visual {
    /// Something without a box and without moves.
    fn still(item: Arc<Item>, track: &Arc<Track>, local: Frame, opacity: f64) -> Self {
        Self {
            item,
            track: Arc::clone(track),
            local,
            source: 0.0,
            opacity,
            motion: Motion::default(),
            cut: TransitionEffect::default(),
            clip_box: None,
        }
    }
}

impl Lane {
    fn new(track: &Track, starts: &[Frame]) -> Self {
        if track.hidden == Some(true) || track.kind == TrackKind::Audio {
            return Self::default();
        }
        let items = track.items.iter().zip(starts).enumerate();
        let spans = items.map(|(index, (item, start))| {
            (item.item_type != ItemType::Captions).then(|| Span::new(track, index, *start))
        });
        Self {
            spans: spans.collect(),
            cards: track.items.iter().map(|_| OnceLock::new()).collect(),
            dips: dips_of(track, starts),
        }
    }

    /// None for an item that is never drawn. Captions may show a card at any of their frames.
    fn frames_drawn(&self, place: usize, item: &Item) -> Option<Range<Frame>> {
        let start = item.start.unwrap_or(0.0);
        let span = self.spans.get(place)?.as_ref();
        Some(span.map_or(start..start + item.duration, |span| span.from..span.to))
    }
}

/// The frames of two ranges, which touch.
fn joined(a: Option<Range<Frame>>, b: Option<Range<Frame>>) -> Option<Range<Frame>> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.start.min(b.start)..a.end.max(b.end)),
        (a, b) => a.or(b),
    }
}

fn dips_of(track: &Track, starts: &[Frame]) -> Vec<Dip> {
    if !track.is_main() {
        return Vec::new();
    }
    let into = track.items.iter().zip(starts).skip(1);
    into.filter_map(|(item, cut)| {
        let transition = item.transition_in.as_ref()?;
        let colour = dip_colour(&transition.module).filter(|_| transition.duration > 0.0)?;
        let mut props = Object::new();
        json::insert(&mut props, "color", Value::from(colour));
        let id = format!("dip:{}", item.id);
        let mut layer = Item::new(id, ItemType::Component, transition.duration);
        layer.component = Some(SOLID.to_owned());
        layer.props = Some(props);
        Some(Dip {
            item: Arc::new(layer),
            cut: *cut,
        })
    })
    .collect()
}

impl Dip {
    fn at(&self, track: &Arc<Track>, frame: Frame) -> Option<Visual> {
        let half = self.item.duration / 2.0;
        let start = self.cut - half;
        let opacity = if frame < self.cut {
            (frame - start) / half
        } else {
            1.0 - (frame - self.cut) / half
        };
        let shows = (start..self.cut + half).contains(&frame);
        shows.then(|| {
            let layer = Arc::clone(&self.item);
            Visual::still(layer, track, frame - start, opacity.clamp(0.0, 1.0))
        })
    }
}

/// The box of a clip's picture or of a drawn component.
fn box_of(project: &Project, item: &Item, local: Frame) -> Option<ClipBox> {
    let media = media_of(project, item)
        .filter(|media| item.item_type == ItemType::Clip && media.kind != MediaKind::Audio);
    let Some(media) = media else {
        return component_box(item, &project.canvas, local);
    };
    let untouched = Transform::new();
    let transform = item.transform.as_ref().unwrap_or(&untouched);
    let keys = item.keys.as_deref();
    let picture = Size::of_media(media);
    let clip_box = ClipBox::at(transform, keys, &project.canvas, picture, local);
    let pulse = pulse_of(item).filter(|_| takes_effects(media));
    Some(pulse.map_or(clip_box, |pulse| {
        clip_box.zoomed(pulse.zoom_at(local / project.canvas.fps))
    }))
}

fn graphic_opacity(item: &Item) -> f64 {
    let transform = item.transform.as_ref();
    let opacity = transform.and_then(|transform| transform.opacity);
    opacity.map_or(1.0, |opacity| opacity.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField;

    use super::*;

    fn timeline() -> Timeline {
        let project = json!({
            "format": "uncut/0",
            "name": "Ranges",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{
                "id": "film", "kind": "video", "name": "Film", "path": "film.mp4",
                "probe": { "frames": 900, "hasAudio": true },
            }],
            "tracks": [
                { "id": "titles", "kind": "text", "name": "Titles", "items": [
                    { "id": "title", "type": "text", "text": "Hi", "start": 5, "duration": 20 },
                ] },
                { "id": "main", "kind": "video", "name": "Main", "role": "main", "items": [
                    { "id": "first", "type": "clip", "media": "film", "duration": 60 },
                    { "id": "second", "type": "clip", "media": "film", "in": 100, "duration": 60,
                      "transitionIn": { "module": "transition.crossfade", "duration": 20 } },
                ] },
                { "id": "hidden", "kind": "video", "name": "Hidden", "hidden": true, "items": [
                    { "id": "heard", "type": "clip", "media": "film", "start": 0, "duration": 10 },
                    { "id": "neither", "type": "clip", "media": "film", "start": 10, "duration": 10,
                      "mute": true },
                ] },
            ],
        });
        Timeline::new(&Arc::new(Project::from_value(project).unwrap()))
    }

    fn playing(timeline: &Timeline, frames: Range<Frame>) -> Vec<(String, Range<Frame>)> {
        let items = timeline.items_in(frames).into_iter();
        let named = items.map(|playing| (playing.item.id.clone(), playing.frames));
        named.collect()
    }

    #[test]
    fn a_range_has_what_a_transition_brings_into_it() {
        let timeline = timeline();
        let found = playing(&timeline, 50.0..55.0);
        let expected = [("first", 0.0..70.0), ("second", 50.0..120.0)];
        assert_eq!(found, expected.map(|(id, frames)| (id.to_owned(), frames)));
        assert_eq!(playing(&timeline, 70.0..71.0).len(), 1);
        assert_eq!(playing(&timeline, 120.0..200.0), []);
    }

    #[test]
    fn a_range_has_what_is_only_heard_and_not_what_does_nothing() {
        let ids = playing(&timeline(), 0.0..20.0);
        let ids: Vec<_> = ids.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["first", "heard", "title"]);
    }
}

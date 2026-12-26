use std::sync::{Arc, OnceLock};

use serde_json::Value;
use uncut_compat::json;
use uncut_model::{Frame, Item, ItemType, MediaKind, Object, Project, Track, TrackKind, Transform};

use crate::captions::{Cards, caption_at};
use crate::clip_box::{ClipBox, Size};
use crate::component::{SOLID, component_box};
use crate::effects::{pulse_of, takes_effects};
use crate::layout::Layout;
use crate::moves::{BlendedEnds, Motion, moves_at};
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

/// A project that doesn't change, prepared to be asked for one frame after another.
#[derive(Debug)]
pub struct Timeline {
    project: Arc<Project>,
    layout: Layout,
    /// Of every track.
    lanes: Vec<Lane>,
}

/// What shows on a track.
#[derive(Debug, Default)]
struct Lane {
    /// By item. None for captions, which show their cards.
    spans: Vec<Option<Span>>,
    /// By item. Made when a frame first needs them.
    cards: Vec<OnceLock<Cards>>,
    dips: Vec<Dip>,
}

/// The colour over a cut: opaque on the cut, gone half the transition before and after it.
#[derive(Debug)]
struct Dip {
    item: Arc<Item>,
    cut: Frame,
}

impl Timeline {
    pub fn new(project: &Arc<Project>) -> Self {
        let layout = Layout::new(&project.tracks);
        let tracks = project.tracks.iter().enumerate();
        let lanes = tracks.map(|(index, track)| Lane::new(track, layout.starts(index)));
        Self {
            lanes: lanes.collect(),
            layout,
            project: Arc::clone(project),
        }
    }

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
                    None => visuals.extend(self.card_at(track, lane, index, frame)),
                }
            }
            visuals.extend(lane.dips.iter().filter_map(|dip| dip.at(track, frame)));
        }
        visuals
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

    fn card_at(
        &self,
        track: &Arc<Track>,
        lane: &Lane,
        index: usize,
        frame: Frame,
    ) -> Option<Visual> {
        let item = &track.items[index];
        let cards = lane.cards[index].get_or_init(|| Cards::new(&self.project, item));
        let card = caption_at(&self.project, item, cards, frame)?;
        let start = card.start.unwrap_or(0.0);
        Some(Visual::still(Arc::new(card), track, frame - start, 1.0))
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

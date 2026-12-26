use std::collections::HashMap;
use std::sync::Arc;

use uncut_model::timeline::{resolve_starts, timeline_problems};
use uncut_model::{Edge, Frame, Item, ItemType, Marker, Project, Scene, TimedModule, Track};

use super::EditError;
use super::cut::Cutter;
use super::draft::{Halt, Part};
use crate::layout::Layout;

/// Taking a transition away can make the next one wrong: this often is enough.
const TRANSITION_PASSES: usize = 4;

/// The frames [from, to).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameRange {
    pub from: Frame,
    pub to: Frame,
}

impl FrameRange {
    /// The whole frames of the range that a project has. None without any.
    pub fn within(self, project: &Project) -> Option<Self> {
        let end = Layout::new(&project.tracks).duration;
        let range = Self {
            from: self.from.floor().max(0.0),
            to: self.to.ceil().min(end),
        };
        (range.to > range.from).then_some(range)
    }
}

/// A part of the timeline as a project of its own that begins at frame 0, without locks. Else why
/// there is none. A move or a fade the range cuts through keeps what is left of it.
pub fn slice_project(project: &Project, range: FrameRange) -> Result<Project, String> {
    match try_slice(project, range) {
        Ok(part) => part,
        Err(refused) => Err(refused.message),
    }
}

/// `slice_project` that tells a part that can't be from a cut that was refused, which happens only
/// when ids repeat.
pub(crate) fn try_slice(
    project: &Project,
    range: FrameRange,
) -> Result<Result<Project, String>, EditError> {
    let Some(range) = range.within(project) else {
        return Ok(Err("That part of the timeline is empty.".to_owned()));
    };
    let tracks = Slicer::new(project, range)
        .cut()
        .map_err(|halt| match halt {
            Halt::Refused(error) => error,
            unread @ Halt::Unread => EditError::new(unread.into_message()),
        })?;
    let mut part = Project {
        tracks,
        markers: project
            .markers
            .as_ref()
            .map(|markers| range.markers(markers)),
        scenes: project.scenes.as_ref().map(|scenes| range.scenes(scenes)),
        ..project.clone()
    };
    remove_unfit_transitions(&mut part);
    Ok(match timeline_problems(&part).first() {
        None => Ok(part),
        Some(problem) => Err(format!(
            "That part can't be exported on its own: {}.",
            problem.message
        )),
    })
}

impl FrameRange {
    fn markers(self, markers: &[Marker]) -> Vec<Marker> {
        let inside = markers.iter().filter(|marker| self.contains(marker.frame));
        let moved = inside.map(|marker| Marker {
            frame: marker.frame - self.from,
            ..marker.clone()
        });
        moved.collect()
    }

    fn scenes(self, scenes: &[Scene]) -> Vec<Scene> {
        let inside = scenes
            .iter()
            .filter(|scene| scene.end > self.from && scene.start < self.to);
        let moved = inside.map(|scene| Scene {
            start: (scene.start - self.from).max(0.0),
            end: scene.end.min(self.to) - self.from,
            ..scene.clone()
        });
        moved.collect()
    }

    fn contains(self, frame: Frame) -> bool {
        (self.from..self.to).contains(&frame)
    }
}

/// The frames a range cuts off the start and the end of an item.
#[derive(Clone, Copy, Default)]
struct CutOff {
    head: Frame,
    tail: Frame,
}

/// Cuts the items as ops would, which find an item by its id: of two with the same id both cuts
/// reach the first.
struct Slicer<'a> {
    project: &'a Project,
    range: FrameRange,
    starts: HashMap<&'a str, Frame>,
    has_repeated_ids: bool,
    /// By track and item. None for those outside the range.
    items: Vec<Vec<Option<Item>>>,
    cut_off: HashMap<&'a str, CutOff>,
    /// Where the items start that have a start of their own.
    moved: HashMap<&'a str, Frame>,
}

impl<'a> Slicer<'a> {
    fn new(project: &'a Project, range: FrameRange) -> Self {
        let starts = resolve_starts(&project.tracks);
        let tracks = project.tracks.iter();
        let count: usize = tracks.clone().map(|track| track.items.len()).sum();
        let unlocked = |item: &Arc<Item>| {
            Some(Item {
                locked: None,
                ..Item::clone(item)
            })
        };
        Self {
            project,
            range,
            has_repeated_ids: starts.len() < count,
            starts,
            items: tracks
                .map(|track| track.items.iter().map(unlocked).collect())
                .collect(),
            cut_off: HashMap::new(),
            moved: HashMap::new(),
        }
    }

    fn cut(mut self) -> Result<Vec<Arc<Track>>, Halt> {
        let project = self.project;
        let media: Vec<_> = project.media.iter().cloned().map(Part::Read).collect();
        let cutter = Cutter {
            media: &media,
            fps: project.canvas.fps,
        };
        for (track, on) in project.tracks.iter().enumerate() {
            for index in 0..on.items.len() {
                self.cut_item(&cutter, track, index)?;
            }
        }
        let items = std::mem::take(&mut self.items);
        let tracks = project.tracks.iter().zip(items);
        Ok(tracks
            .map(|(track, items)| self.finish(track, items))
            .collect())
    }

    fn cut_item(&mut self, cutter: &Cutter, track: usize, index: usize) -> Result<(), Halt> {
        let on = &self.project.tracks[track];
        let item = &on.items[index];
        let start = self.starts[item.id.as_str()];
        let FrameRange { from, to } = self.range;
        if item.item_type == ItemType::Captions && item.covers_main == Some(true) {
            self.moved.insert(&item.id, f64::max(0.0, start - from));
            return Ok(());
        }
        let end = start + item.duration;
        let is_outside = end <= from || start >= to;
        let is_cut = index == 0 || self.cuts_transition(item, start);
        let Some(target) = self.target(track, index) else {
            return Ok(());
        };
        if is_outside {
            *target = None;
            return Ok(());
        }
        let Some(cut) = target else {
            return Ok(());
        };
        let off = CutOff {
            head: f64::max(0.0, from - start),
            tail: f64::max(0.0, end - to),
        };
        for (edge, frames) in [(Edge::Start, off.head), (Edge::End, off.tail)] {
            if frames > 0.0 {
                cutter.trim(cut, edge, frames)?;
            }
        }
        if on.is_main() && item.transition_in.is_some() && is_cut {
            cut.transition_in = None;
        }
        if off.head > 0.0 || off.tail > 0.0 {
            self.cut_off.insert(&item.id, off);
        }
        if !on.is_main() {
            self.moved.insert(&item.id, start.max(from) - from);
        }
        Ok(())
    }

    /// The item an op with this item's id would reach.
    fn target(&mut self, track: usize, index: usize) -> Option<&mut Option<Item>> {
        if !self.has_repeated_ids {
            return self.items[track].get_mut(index);
        }
        let id = &self.project.tracks[track].items[index].id;
        let mut items = self.items.iter_mut().flatten();
        items.find(|item| item.as_ref().is_some_and(|item| item.id == *id))
    }

    /// Whether the range begins in the transition into an item, or before what plays there.
    fn cuts_transition(&self, item: &Item, start: Frame) -> bool {
        item.transition_in.as_ref().is_some_and(|transition| {
            let half = (transition.duration / 2.0).ceil();
            start <= self.range.from
                || start - half < self.range.from
                || start + half > self.range.to
        })
    }

    /// A track with its items in their places in the part.
    fn finish(&self, track: &Track, items: Vec<Option<Item>>) -> Arc<Track> {
        let mut items: Vec<Item> = items.into_iter().flatten().collect();
        let mut end = 0.0;
        for item in &mut items {
            let id = item.id.as_str();
            if track.is_main() {
                let start = f64::max(end, self.starts[id] - self.range.from);
                item.gap = Some(start - end).filter(|gap| *gap > 0.0);
                end = start + item.duration;
            }
            if let Some(start) = self.moved.get(id) {
                item.start = Some(*start);
            }
            let off = self.cut_off.get(id).copied().unwrap_or_default();
            shorten_ends(item, off);
            fit_into_duration(item);
        }
        Arc::new(Track {
            items: items.into_iter().map(Arc::new).collect(),
            locked: None,
            ..track.clone()
        })
    }
}

fn shorten_ends(item: &mut Item, CutOff { head, tail }: CutOff) {
    if head > 0.0 {
        item.fade_in = shortened(item.fade_in, head);
        shorten_animation(item, "in", head);
    }
    if tail > 0.0 {
        item.fade_out = shortened(item.fade_out, tail);
        shorten_animation(item, "out", tail);
    }
}

/// What is left of a fade without its first frames.
fn shortened(fade: Option<Frame>, frames: Frame) -> Option<Frame> {
    fade.map(|fade| fade - frames).filter(|fade| *fade > 0.0)
}

fn shorten_animation(item: &mut Item, slot: &str, frames: Frame) {
    let Some(slots) = &mut item.animation else {
        return;
    };
    let is_over = |module: &mut TimedModule| {
        module.duration -= frames;
        module.duration <= 0.0
    };
    if slots.get_mut(slot).is_some_and(is_over) {
        slots.shift_remove(slot);
    }
}

/// Shortens what is longer than an item that was cut.
fn fit_into_duration(item: &mut Item) {
    let duration = item.duration;
    if let Some(slots) = &mut item.animation {
        for module in slots.values_mut() {
            module.duration = module.duration.min(duration);
        }
    }
    item.animation = item.animation.take().filter(|slots| !slots.is_empty());
    if let Some(keys) = &mut item.gain_keys {
        keys.retain(|key| key.frame <= duration);
    }
    item.gain_keys = item.gain_keys.take().filter(|keys| !keys.is_empty());
    if item.fade_in.unwrap_or(0.0) + item.fade_out.unwrap_or(0.0) > duration {
        item.fade_in = item.fade_in.map(|fade| fade.min(duration));
        let left = duration - item.fade_in.unwrap_or(0.0);
        item.fade_out = item.fade_out.map(|fade| fade.min(left));
        item.fade_out = item.fade_out.filter(|fade| *fade > 0.0);
    }
}

/// Transitions that no longer fit beside a clip that was cut go.
fn remove_unfit_transitions(project: &mut Project) {
    for _ in 0..TRANSITION_PASSES {
        let problems = timeline_problems(project);
        let unfit: Vec<_> = problems
            .iter()
            .filter(|problem| problem.code.starts_with("transition-"))
            .filter_map(|problem| problem.path.split("/items/").nth(1))
            .collect();
        if unfit.is_empty() {
            return;
        }
        for track in &mut project.tracks {
            for item in &mut Arc::make_mut(track).items {
                if unfit.contains(&item.id.as_str()) {
                    Arc::make_mut(item).transition_in = None;
                }
            }
        }
    }
}

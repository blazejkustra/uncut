use std::collections::HashMap;
use std::sync::Arc;

use uncut_model::timeline::{resolve_starts, timeline_problems};
use uncut_model::{Edge, Frame, Item, ItemType, Marker, Project, Scene, TimedModule, Track};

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
    let range = range
        .within(project)
        .ok_or("That part of the timeline is empty.")?;
    let media: Vec<_> = project.media.iter().cloned().map(Part::Read).collect();
    let slicer = Slicer {
        cutter: Cutter {
            media: &media,
            fps: project.canvas.fps,
        },
        range,
    };
    let starts = resolve_starts(&project.tracks);
    let tracks = project.tracks.iter();
    let tracks = tracks.map(|track| slicer.track(track, &starts));
    let mut part = Project {
        tracks: tracks.collect::<Result<_, _>>()?,
        markers: project
            .markers
            .as_ref()
            .map(|markers| range.markers(markers)),
        scenes: project.scenes.as_ref().map(|scenes| range.scenes(scenes)),
        ..project.clone()
    };
    remove_unfit_transitions(&mut part);
    match timeline_problems(&part).first() {
        None => Ok(part),
        Some(problem) => Err(format!(
            "That part can't be exported on its own: {}.",
            problem.message
        )),
    }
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

struct Slicer<'a> {
    cutter: Cutter<'a>,
    range: FrameRange,
}

impl Slicer<'_> {
    fn track(&self, track: &Track, starts: &HashMap<&str, Frame>) -> Result<Arc<Track>, String> {
        let mut items: Vec<Arc<Item>> = Vec::new();
        let mut end = 0.0;
        for (index, item) in track.items.iter().enumerate() {
            let start = starts[item.id.as_str()];
            let Some(mut item) = self.item(item, start)? else {
                continue;
            };
            if track.is_main() {
                if index == 0 || self.cuts_transition(&item, start) {
                    item.transition_in = None;
                }
                let start = f64::max(end, start - self.range.from);
                item.gap = Some(start - end).filter(|gap| *gap > 0.0);
                end = start + item.duration;
            } else {
                item.start = Some((start - self.range.from).max(0.0));
            }
            items.push(Arc::new(item));
        }
        Ok(Arc::new(Track {
            items,
            locked: None,
            ..track.clone()
        }))
    }

    /// The part of an item inside the range.
    fn item(&self, item: &Item, start: Frame) -> Result<Option<Item>, String> {
        let mut item = Item {
            locked: None,
            ..item.clone()
        };
        let follows_main = item.item_type == ItemType::Captions && item.covers_main == Some(true);
        let mut head = 0.0;
        let mut tail = 0.0;
        if !follows_main {
            let end = start + item.duration;
            if end <= self.range.from || start >= self.range.to {
                return Ok(None);
            }
            head = f64::max(0.0, self.range.from - start);
            tail = f64::max(0.0, end - self.range.to);
        }
        for (edge, frames) in [(Edge::Start, head), (Edge::End, tail)] {
            if frames > 0.0 {
                let trimmed = self.cutter.trim(&mut item, edge, frames);
                trimmed.map_err(Halt::into_message)?;
            }
        }
        if head > 0.0 {
            item.fade_in = shortened(item.fade_in, head);
            shorten_animation(&mut item, "in", head);
        }
        if tail > 0.0 {
            item.fade_out = shortened(item.fade_out, tail);
            shorten_animation(&mut item, "out", tail);
        }
        fit_into_duration(&mut item);
        Ok(Some(item))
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

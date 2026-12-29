use uncut_model::transition::overlaps;
use uncut_model::{Canvas, Frame, ModuleId, TimedModule, Track};

use crate::transition::{TransitionEffect, incoming, outgoing};

/// The frames an item is drawn over, and how the transitions at its cuts meet it.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// Where the item itself starts.
    pub start: Frame,
    pub from: Frame,
    /// The first frame it isn't drawn at.
    pub to: Frame,
    /// The clips overlap at its start.
    pub overlap_in: Option<Overlap>,
    /// The clips overlap at its end.
    pub overlap_out: Option<Overlap>,
    /// A transition blends its start, so its own move in doesn't play.
    pub blends_in: bool,
    pub blends_out: bool,
}

/// A transition during which both clips play.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlap {
    pub module: ModuleId,
    /// Frames on each side of the cut.
    pub half: Frame,
}

impl Overlap {
    fn of(transition: Option<&TimedModule>) -> Option<Self> {
        let transition = transition
            .filter(|transition| overlaps(&transition.module) && transition.duration > 0.0)?;
        Some(Self {
            module: transition.module.clone(),
            half: transition.duration / 2.0,
        })
    }
}

impl Span {
    pub fn new(track: &Track, index: usize, start: Frame) -> Self {
        let (into, out) = transitions_at(track, index);
        let (overlap_in, overlap_out) = (Overlap::of(into), Overlap::of(out));
        let half = |overlap: &Option<Overlap>| overlap.as_ref().map_or(0.0, |overlap| overlap.half);
        Self {
            start,
            from: start - half(&overlap_in),
            to: start + track.items[index].duration + half(&overlap_out),
            blends_in: into.is_some(),
            blends_out: out.is_some(),
            overlap_in,
            overlap_out,
        }
    }

    pub fn contains(&self, frame: Frame) -> bool {
        (self.from..self.to).contains(&frame)
    }

    /// What the transitions at its cuts do to the item.
    pub fn transition_at(&self, frame: Frame, canvas: &Canvas) -> TransitionEffect {
        let into = self.overlap_in.as_ref().and_then(|overlap| {
            let share = share(frame - self.from, overlap);
            (share < 1.0).then(|| incoming(&overlap.module, share, canvas))
        });
        let out = self.overlap_out.as_ref().and_then(|overlap| {
            let share = share(frame - (self.to - 2.0 * overlap.half), overlap);
            (share > 0.0).then(|| outgoing(&overlap.module, share, canvas))
        });
        let into = into.unwrap_or_default();
        out.map_or(into, |out| TransitionEffect {
            opacity: into.opacity,
            ..out
        })
    }
}

/// The transitions at the two ends of an item. Only the main track has any.
pub fn transitions_at(track: &Track, index: usize) -> (Option<&TimedModule>, Option<&TimedModule>) {
    if !track.is_main() {
        return (None, None);
    }
    let into = |index: usize| track.items.get(index)?.transition_in.as_ref();
    (into(index), into(index + 1))
}

fn share(frames: Frame, overlap: &Overlap) -> f64 {
    (frames / (2.0 * overlap.half)).clamp(0.0, 1.0)
}

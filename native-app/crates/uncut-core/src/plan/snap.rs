use std::collections::HashSet;

use uncut_compat::number::round;
use uncut_model::{Edge, Frame, Id};

use super::beats::Beats;
use super::desk::{Desk, Spot};

/// How close on the screen an edge comes to a target before it sticks to it.
pub const SNAP_PIXELS: f64 = 6.0;

/// What moving edges stick to. Gather the targets once, when a gesture starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Snap {
    pub targets: Vec<Frame>,
    /// In frames: `SNAP_PIXELS` at the zoom.
    pub threshold: Frame,
}

/// An edge at a target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapped {
    /// How far the edge has to go.
    pub shift: Frame,
    pub at: Frame,
}

/// A frame, and the target it stuck to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnappedFrame {
    pub frame: Frame,
    pub snap_at: Option<Frame>,
}

impl Snap {
    /// The nearest target of any of the edges. The first of equally near ones wins.
    pub fn nearest(&self, edges: impl IntoIterator<Item = Frame>) -> Option<Snapped> {
        let mut best: Option<Snapped> = None;
        for edge in edges {
            for at in &self.targets {
                let shift = at - edge;
                let is_nearer = best.is_none_or(|best| shift.abs() < best.shift.abs());
                if shift.abs() <= self.threshold && is_nearer {
                    best = Some(Snapped { shift, at: *at });
                }
            }
        }
        best
    }
}

/// `Snap::nearest`, for when snapping may be off.
pub(super) fn nearest(
    snap: Option<&Snap>,
    edges: impl IntoIterator<Item = Frame>,
) -> Option<Snapped> {
    snap?.nearest(edges)
}

/// Frames in the order they were found, each once.
#[derive(Default)]
struct Targets {
    frames: Vec<Frame>,
    seen: HashSet<u64>,
}

impl Targets {
    fn add(&mut self, frame: Frame) {
        let without_sign = frame + 0.0;
        if self.seen.insert(without_sign.to_bits()) {
            self.frames.push(without_sign);
        }
    }

    fn extend(&mut self, frames: impl IntoIterator<Item = Frame>) {
        frames.into_iter().for_each(|frame| self.add(frame));
    }

    fn add_edges(&mut self, spot: &Spot) {
        self.add(spot.start);
        self.add(spot.end());
    }
}

impl Desk {
    fn fixed_targets(&self, playhead: Frame) -> Targets {
        let project = self.project();
        let markers = project.markers.iter().flatten();
        let notes = project.review_notes.iter().flatten();
        let mut targets = Targets::default();
        targets.extend([0.0, playhead.floor()]);
        targets.extend(markers.map(|marker| marker.frame));
        targets.extend(notes.map(|note| note.frame));
        targets
    }

    /// What the edges of the `moving` items stick to: the start, the playhead, markers, review
    /// notes, and the edges and beats of every other item.
    pub fn snap_targets(
        &self,
        playhead: Frame,
        moving: &HashSet<Id>,
        beats: Option<&Beats>,
    ) -> Vec<Frame> {
        let stays = |spot: &Spot| !moving.contains(&spot.item.id);
        let mut targets = self.fixed_targets(playhead);
        for spot in self.spots().filter(&stays) {
            targets.add_edges(&spot);
        }
        targets.extend(self.beat_targets(beats, stays));
        targets.frames
    }

    /// What an edge being trimmed sticks to. Its own place isn't a target, nor are the main clips
    /// that move along with it.
    pub fn trim_snap_targets(
        &self,
        playhead: Frame,
        item: &str,
        edge: Edge,
        beats: Option<&Beats>,
    ) -> Vec<Frame> {
        let Some(trimmed) = self.find(item) else {
            return Vec::new();
        };
        let own = match edge {
            Edge::Start => trimmed.start,
            Edge::End => trimmed.end(),
        };
        let ripples =
            |spot: &Spot| spot.is_main() && trimmed.is_main() && spot.index > trimmed.index;
        let stays = |spot: &Spot| spot.item.id != item && !ripples(spot);
        let mut targets = self.fixed_targets(playhead);
        for spot in self.spots().filter(&stays) {
            targets.add_edges(&spot);
        }
        targets.extend(self.beat_targets(beats, stays));
        targets.extend(self.own_trim_beats(&trimmed, edge, beats));
        targets.frames.retain(|frame| *frame != own);
        targets.frames
    }

    /// Where the playhead goes when it's dragged to `frame`: to a beat within `threshold` frames.
    pub fn snap_playhead(
        &self,
        frame: Frame,
        beats: Option<&Beats>,
        threshold: Frame,
    ) -> SnappedFrame {
        let targets = self.beat_targets(beats, |_| true);
        let hit = Snap { targets, threshold }.nearest([frame]);
        SnappedFrame {
            frame: hit.map_or(frame, |hit| hit.at),
            snap_at: hit.map(|hit| hit.at),
        }
    }
}

/// Where the blade cuts when it's pressed at `frame`: at the nearest target, else at that frame,
/// rounded. `snap` holds the targets of the item under it.
pub fn blade_frame(frame: Frame, snap: Option<&Snap>) -> SnappedFrame {
    let hit = nearest(snap, [frame]);
    SnappedFrame {
        frame: hit.map_or_else(|| round(frame), |hit| hit.at),
        snap_at: hit.map(|hit| hit.at),
    }
}

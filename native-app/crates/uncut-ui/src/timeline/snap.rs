//! What an edge sticks to while it is dragged.

use super::board::Board;

/// How near an edge must come, in points at any zoom.
pub const PULL: f64 = 8.0;

/// In the order that decides between two equally near ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    Playhead,
    Start,
    Edge,
    Marker,
}

#[derive(Clone, Debug, Default)]
pub struct Snap {
    targets: Vec<(f64, Rank)>,
    pull: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub shift: f64,
    pub at: f64,
}

impl Snap {
    pub fn off() -> Self {
        Self::default()
    }

    /// `without` are the clips that move along.
    pub fn new(board: &Board, playhead: f64, without: &[&str], points_per_frame: f64) -> Self {
        let markers = board.project.markers.iter().flatten();
        let notes = board.project.review_notes.iter().flatten();
        let marks = markers
            .map(|marker| marker.frame)
            .chain(notes.map(|note| note.frame));
        let edges = board
            .clips()
            .map(|(_, clip)| clip)
            .filter(|clip| !without.contains(&clip.id()))
            .flat_map(|clip| [clip.start, clip.end()]);
        let targets = [(playhead.floor(), Rank::Playhead), (0.0, Rank::Start)]
            .into_iter()
            .chain(edges.map(|frame| (frame, Rank::Edge)))
            .chain(marks.map(|frame| (frame, Rank::Marker)));
        Self {
            targets: targets.collect(),
            pull: PULL / points_per_frame,
        }
    }

    pub fn without_frame(mut self, frame: f64) -> Self {
        self.targets.retain(|(target, _)| *target != frame);
        self
    }

    /// The shift that brings the nearest of the edges onto a target.
    pub fn nearest(&self, edges: &[f64]) -> Option<Hit> {
        let pairs = edges.iter().flat_map(|edge| {
            let near = self
                .targets
                .iter()
                .map(move |(at, rank)| (at - edge, *at, *rank));
            near.filter(|(shift, ..)| shift.abs() <= self.pull)
        });
        let best = pairs.min_by(|a, b| {
            let distance = a.0.abs().total_cmp(&b.0.abs());
            distance.then(a.2.cmp(&b.2))
        });
        best.map(|(shift, at, _)| Hit { shift, at })
    }
}

#[cfg(test)]
mod tests {
    use super::super::board::tests::sample;
    use super::*;

    #[test]
    fn the_nearest_edge_wins_and_the_pull_is_in_points() {
        let snap = Snap::new(&sample(), 104.0, &[], 1.0);
        assert_eq!(
            snap.nearest(&[101.0]),
            Some(Hit {
                shift: -1.0,
                at: 100.0
            })
        );
        assert_eq!(
            snap.nearest(&[103.0]),
            Some(Hit {
                shift: 1.0,
                at: 104.0
            })
        );
        assert_eq!(snap.nearest(&[50.0]), None);
        let far_out = Snap::new(&sample(), 104.0, &[], 0.1);
        assert_eq!(far_out.nearest(&[50.0 + 60.0]).unwrap().at, 104.0);
    }

    #[test]
    fn clips_that_move_along_are_no_target() {
        let snap = Snap::new(&sample(), 500.0, &["b", "u", "c"], 1.0);
        assert_eq!(snap.nearest(&[119.0]), None);
    }

    #[test]
    fn a_tie_goes_to_the_playhead() {
        let snap = Snap::new(&sample(), 100.0, &[], 1.0);
        assert_eq!(snap.targets[0].1, Rank::Playhead);
        assert_eq!(snap.nearest(&[99.0]).unwrap().at, 100.0);
    }

    #[test]
    fn nothing_pulls_when_it_is_off() {
        assert_eq!(Snap::off().nearest(&[0.0]), None);
    }
}

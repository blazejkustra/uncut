//! Dragging an edge. A clip of the main track keeps its start and what follows closes up.

use uncut_core::plan::Snap;

use super::super::board::Board;
use super::super::geometry::Edge;
use super::{Plan, Planned};

/// What goes along with a trimmed clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Along {
    /// The items linked to it.
    pub mates: bool,
    /// What lies over the footage of the main track keeps its moment of it.
    pub overlays: bool,
}

#[cfg(test)]
impl Along {
    const ALL: Self = Self {
        mates: true,
        overlays: true,
    };
}

impl From<Edge> for uncut_model::Edge {
    fn from(edge: Edge) -> Self {
        match edge {
            Edge::Start => Self::Start,
            Edge::End => Self::End,
        }
    }
}

/// Moves an edge by some frames, positive to the right, as far as the media, the neighbours and
/// what the clip holds let it. The edges of a group go together.
pub fn trim(
    board: &Board,
    id: &str,
    edge: Edge,
    frames: f64,
    snap: Option<&Snap>,
    along: Along,
) -> Planned {
    let desk = board.desk();
    let has_group = desk.with_groups(&[id.to_string()]).len() > 1;
    let trimmed = match has_group && along.mates {
        true => desk.trim_group(id, edge.into(), frames, snap)?,
        false => desk.trim(id, edge.into(), frames, snap)?,
    };
    let is_main = desk.find(id).is_some_and(|spot| spot.is_main());
    let mut plan = trimmed.plan;
    if is_main && along.overlays {
        plan = desk.with_overlays(plan);
    }
    if !along.mates {
        plan = plan.alone(id);
    }
    Ok(Plan::landing(board, plan)?.stuck_to(trimmed.snap_at))
}

/// Trims the clips at a cut for a transition they lack footage for.
pub fn trim_to_fit(board: &Board, id: &str, module: &str, length: Option<f64>) -> Planned {
    let plan = board.desk().trim_to_fit(id, module, length)?;
    Ok(Plan::from(plan).moving_footage(board, id))
}

/// Moves the end. What lies over the footage follows if it is to.
pub fn set_length(board: &Board, id: &str, length: f64) -> Planned {
    let clip = board
        .clip(id)
        .ok_or("That item isn't in the project any more.")?;
    let along = Along {
        mates: true,
        overlays: false,
    };
    let plan = trim(board, id, Edge::End, length - clip.duration, None, along)?;
    Ok(plan.moving_footage(board, id))
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::{lands, sent};
    use super::super::{Drop, Place, move_clips};
    use super::*;
    use serde_json::json;

    const ALONE: Along = Along {
        mates: false,
        overlays: true,
    };

    fn trimmed(id: &str, edge: Edge, frames: f64) -> Plan {
        trim(&sample(), id, edge, frames, None, Along::ALL).unwrap()
    }

    fn place<'a>(plan: &'a Plan, id: &str) -> &'a Place {
        plan.places.iter().find(|place| place.id == id).unwrap()
    }

    #[test]
    fn the_main_track_closes_up_behind_a_shorter_clip() {
        let plan = trimmed("a", Edge::End, -30.0);
        assert_eq!(
            sent(&plan),
            json!([{ "op": "trim_item", "item": "a", "edge": "end", "frames": 30 }])
        );
        assert_eq!(lands(&plan, "a"), (0.0, 70.0));
        assert_eq!(lands(&plan, "b"), (90.0, 60.0));
        assert_eq!(lands(&plan, "s"), (0.0, 70.0));
        assert_eq!(lands(&plan, "u"), (90.0, 60.0));
    }

    #[test]
    fn a_trim_from_the_left_keeps_the_start_and_eats_into_the_media() {
        let plan = trimmed("a", Edge::Start, 20.0);
        let a = place(&plan, "a");
        assert_eq!((a.start, a.duration, a.source_in), (0.0, 80.0, 50.0));
        assert_eq!(lands(&plan, "t"), (0.0, 50.0));
        assert_eq!(
            sent(&plan)[1],
            json!({ "op": "move_item", "item": "t", "start": 0 })
        );
    }

    #[test]
    fn the_media_ends_the_drag() {
        assert_eq!(place(&trimmed("a", Edge::Start, -90.0), "a").source_in, 0.0);
        assert_eq!(place(&trimmed("a", Edge::End, 900.0), "a").duration, 270.0);
        let one_frame = trimmed("a", Edge::End, -900.0);
        assert_eq!(place(&one_frame, "a").duration, 1.0);
    }

    #[test]
    fn a_transition_keeps_the_media_and_length_it_needs() {
        let left = trimmed("c", Edge::Start, -50.0);
        assert!(left.ops.is_empty());
        let shorter = trimmed("c", Edge::Start, 39.0);
        assert_eq!(place(&shorter, "c").duration, 20.0);
        let before = trimmed("b", Edge::End, -59.0);
        assert_eq!(place(&before, "b").duration, 20.0);
    }

    #[test]
    fn a_free_clip_stops_at_its_neighbour() {
        let board = sample();
        let plan = trim(&board, "s", Edge::End, 60.0, None, ALONE).unwrap();
        assert_eq!(lands(&plan, "s"), (0.0, 120.0));
        let text = trimmed("t", Edge::Start, -50.0);
        assert_eq!(lands(&text, "t"), (0.0, 60.0));
    }

    #[test]
    fn an_edge_sticks_to_the_playhead() {
        let board = sample();
        let targets = board
            .desk()
            .trim_snap_targets(84.0, "a", uncut_model::Edge::End, None);
        let snap = Snap {
            targets,
            threshold: 4.0,
        };
        let plan = trim(&board, "a", Edge::End, -14.0, Some(&snap), Along::ALL).unwrap();
        assert_eq!((plan.snapped, plan.places[0].duration), (Some(84.0), 84.0));
    }

    #[test]
    fn what_lies_over_later_footage_stays_over_it() {
        let plan = trimmed("a", Edge::End, 10.0);
        assert_eq!(plan.ops.len(), 1);
        let text = move_clips(&sample(), &["t".into()], 120.0, Drop::Lane(0), None, false);
        let board = Board::new(&text.unwrap().made(&sample()).unwrap());
        let plan = trim(&board, "a", Edge::End, 10.0, None, Along::ALL).unwrap();
        assert_eq!(lands(&plan, "t").0, 140.0);
    }
}

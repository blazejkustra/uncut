//! Edits that move nothing on the timeline: other frames of a clip's media, and the cut between
//! two items.

use uncut_core::plan::{Planned as CorePlanned, Shifted};

use super::super::board::Board;
use super::{Plan, Planned};

/// A plan with how far it goes, in words.
pub struct Slid {
    pub plan: Planned,
    pub words: String,
}

/// With `solo` the items linked to it stay.
fn slid(board: &Board, id: &str, shifted: CorePlanned<Shifted>, solo: bool) -> Slid {
    let Shifted { plan, tip, .. } = match shifted {
        Ok(shifted) => shifted,
        Err(reason) => {
            return Slid {
                words: reason.clone(),
                plan: Err(reason),
            };
        }
    };
    let plan = if solo { plan.alone(id) } else { plan };
    Slid {
        plan: Plan::landing(board, plan),
        words: tip,
    }
}

/// Pulls the picture along with the pointer: to the right shows earlier frames.
pub fn slip_by_drag(board: &Board, id: &str, by: f64, solo: bool) -> Slid {
    slid(board, id, board.desk().slip_by_drag(id, by), solo)
}

/// Shows frames that much later in the media.
pub fn slip(board: &Board, id: &str, frames: f64) -> Planned {
    slid(board, id, board.desk().slip(id, frames), false).plan
}

/// Moves the cut at the end of an item.
pub fn roll(board: &Board, id: &str, by: f64, solo: bool) -> Slid {
    slid(board, id, board.desk().roll(id, by), solo)
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::{board, sample};
    use super::super::tests::{lands, sent};
    use super::*;
    use serde_json::json;

    #[test]
    fn a_slip_keeps_every_clip_where_it_is() {
        let slid = slip_by_drag(&sample(), "a", 12.0, false);
        let plan = slid.plan.unwrap();
        assert_eq!(slid.words, "Slip -12 frames");
        assert_eq!(
            sent(&plan),
            json!([{ "op": "slip_item", "item": "a", "frames": -12 }])
        );
        assert_eq!(lands(&plan, "a"), (0.0, 100.0));
        assert_eq!(plan.places[0].source_in, 18.0);
    }

    #[test]
    fn a_roll_moves_only_the_cut() {
        let board = board(
            json!([{ "id": "main", "kind": "video", "name": "Footage", "role": "main", "items": [
                { "id": "a", "type": "clip", "media": "m", "in": 30, "duration": 100 },
                { "id": "b", "type": "clip", "media": "m", "in": 40, "duration": 60 },
            ]}]),
        );
        let slid = roll(&board, "a", -10.0, true);
        let plan = slid.plan.unwrap();
        assert_eq!(slid.words, "Cut -10 frames");
        assert_eq!(lands(&plan, "a"), (0.0, 90.0));
        assert_eq!(lands(&plan, "b"), (90.0, 70.0));
    }

    #[test]
    fn what_cant_slide_says_why() {
        let words = |slid: Slid| (slid.plan.is_err(), slid.words);
        let (failed, why) = words(slip_by_drag(&sample(), "t", 5.0, false));
        assert!(failed && why.contains("slip"), "{why}");
        let (failed, why) = words(roll(&sample(), "c", 5.0, false));
        assert!(failed && why.contains("no item right after"), "{why}");
    }
}

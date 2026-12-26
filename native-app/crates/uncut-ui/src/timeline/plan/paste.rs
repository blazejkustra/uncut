//! Copies of items at another place: paste, duplicate and a drag that copies.

use uncut_core::plan::{Copied, Pasted};
use uncut_model::Id;

use super::super::board::Board;
use super::{Plan, Planned};

fn put(board: &Board, pasted: Pasted) -> Planned {
    Ok(Plan::landing(board, pasted.plan)?.selecting(pasted.items))
}

/// Items go to their own track while it is free there, else to another of its kind, else to a new
/// one. A clip of the main track goes in after the clip under the frame and the rest moves along.
pub fn paste(board: &Board, copied: &[Copied], frame: f64) -> Planned {
    put(board, board.desk().paste(copied, frame)?)
}

/// Copies right after the items themselves.
pub fn duplicate(board: &Board, ids: &[Id]) -> Planned {
    let pasted = board.desk().duplicate(ids);
    put(board, pasted.ok_or("Select something first.")??)
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;
    use serde_json::Value;

    fn pasted(ids: &[&str], frame: f64) -> (Plan, Value) {
        let board = sample();
        let ids: Vec<Id> = ids.iter().map(|id| id.to_string()).collect();
        let plan = paste(&board, &board.desk().copy(&ids), frame).unwrap();
        let sent = sent(&plan);
        (plan, sent)
    }

    #[test]
    fn a_text_lands_on_its_own_track_at_the_frame() {
        let (plan, ops) = pasted(&["t"], 90.0);
        assert_eq!(ops[0]["track"], "titles");
        assert_eq!(ops[0]["item"]["start"], 90);
        assert_eq!(ops[0]["item"]["id"], "t-1");
        assert_eq!(plan.select, ["t-1"]);
        assert_eq!((plan.ghosts[0].lane, plan.ghosts[0].start), (0, 90.0));
    }

    #[test]
    fn a_text_without_room_gets_a_new_track_on_top() {
        let (plan, ops) = pasted(&["t"], 20.0);
        assert_eq!(ops[0]["op"], "add_track");
        assert_eq!(ops[0]["index"], 0);
        assert_eq!(ops[1]["track"], ops[0]["track"]["id"]);
        assert!(plan.ghosts[0].is_new);
    }

    #[test]
    fn a_linked_pair_keeps_together_under_a_new_link() {
        let (plan, ops) = pasted(&["a", "s"], 130.0);
        assert_eq!(ops[0]["track"], "main");
        assert_eq!(ops[0]["index"], 2);
        assert_eq!(ops[1]["track"], "voice");
        assert_eq!(ops[1]["item"]["start"], 180);
        assert_eq!(ops[0]["item"]["link"], ops[1]["item"]["link"]);
        assert_eq!(ops[0]["item"]["link"], "link-1");
        assert_eq!(plan.ghosts[0].start, 180.0);
    }

    #[test]
    fn a_half_of_a_pair_loses_its_link() {
        let (_, ops) = pasted(&["s"], 300.0);
        assert!(ops[0]["item"].get("link").is_none());
    }

    #[test]
    fn a_duplicate_comes_right_after_the_original() {
        let board = sample();
        let plan = duplicate(&board, &["a".into(), "s".into()]).unwrap();
        let ops = sent(&plan);
        assert_eq!(ops[0]["index"], 1);
        assert_eq!(ops[1]["item"]["start"], 100);
        assert!(duplicate(&board, &[]).is_err());
    }
}

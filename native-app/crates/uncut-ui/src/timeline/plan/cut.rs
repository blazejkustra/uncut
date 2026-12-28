//! Splitting, deleting and closing up.

use uncut_core::plan::Split;
use uncut_model::Id;

use super::super::board::Board;
use super::{Plan, Planned};

/// The parts after the cut end up selected.
fn cut(split: Split) -> Plan {
    Plan::from(split.plan).selecting(split.new_ids)
}

/// Splits the selected clips under the playhead. With nothing selected every track is split, and
/// with something selected elsewhere nothing is.
pub fn split(board: &Board, selected: &[Id], frame: f64) -> Planned {
    board.desk().split(selected, frame).map(cut)
}

/// Splits everything under the playhead but captions and what is locked.
pub fn split_all(board: &Board, frame: f64) -> Planned {
    board.desk().split_all(frame).map(cut)
}

/// Splits one clip where the blade was pressed. On its edge there is nothing to cut.
pub fn blade(board: &Board, id: &str, frame: f64, solo: bool) -> Planned {
    board.desk().split_with_blade(id, frame, solo).map(cut)
}

/// Deletes clips and leaves their space, on the main track too.
pub fn delete(board: &Board, ids: &[Id]) -> Planned {
    board.desk().delete(ids).map(Plan::from)
}

/// Deletes clips and closes the space they took.
pub fn ripple_delete(board: &Board, ids: &[Id]) -> Planned {
    let plan = board.desk().delete_closing_up(ids).map(Plan::from)?;
    Ok(plan.moving_the_rest())
}

/// Moves everything after a gap left by its length, linked items with it.
pub fn close_gap(board: &Board, track: &str, next: &str) -> Planned {
    let plan = board.desk().close_gap(track, next).map(Plan::from)?;
    Ok(plan.moving_the_rest())
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::{board, sample};
    use super::super::tests::sent;
    use super::*;
    use serde_json::json;

    #[test]
    fn a_split_cuts_the_selection_and_its_sound_goes_with_it() {
        let plan = split(&sample(), &["a".into(), "s".into()], 40.7).unwrap();
        assert_eq!(
            sent(&plan),
            json!([{ "op": "split_item", "item": "a", "at": 40, "newId": "a-1" }])
        );
        assert_eq!(plan.select, ["a-1"]);
    }

    #[test]
    fn a_split_says_why_it_cannot() {
        let away = split(&sample(), &["a".into()], 150.0).unwrap_err();
        assert_eq!(
            away,
            "Move the playhead over the selected item to split it."
        );
        let further =
            "That's too close to a transition to split there. Move the playhead further from it.";
        assert_eq!(split(&sample(), &["c".into()], 185.0).unwrap_err(), further);
        assert_eq!(split(&sample(), &["b".into()], 170.0).unwrap_err(), further);
        let nothing = split(&sample(), &[], 110.0).unwrap_err();
        assert_eq!(nothing, "Put the playhead over an item to split it.");
        assert!(blade(&sample(), "a", 0.0, false).unwrap().ops.is_empty());
    }

    #[test]
    fn a_locked_sound_stops_the_split_of_its_clip() {
        let board = board(json!([
            { "id": "main", "kind": "video", "name": "Main", "role": "main", "items": [
                { "id": "a", "type": "clip", "media": "m", "in": 0, "duration": 50, "link": "l" },
            ]},
            { "id": "voice", "kind": "audio", "name": "Voice", "locked": true, "items": [
                { "id": "s", "type": "audio", "media": "m", "in": 0, "start": 0, "duration": 50, "link": "l" },
            ]},
        ]));
        let problem = split(&board, &["a".into()], 20.0).unwrap_err();
        assert!(problem.starts_with("Its linked sound is on the Voice track"));
        assert_eq!(split(&board, &[], 20.0).unwrap_err(), problem);
        assert_eq!(blade(&board, "a", 20.0, true).unwrap().ops.len(), 1);
    }

    #[test]
    fn a_ripple_delete_closes_the_space_and_keeps_the_gap_before_it() {
        let plan = ripple_delete(&sample(), &["b".into()]).unwrap();
        assert_eq!(
            sent(&plan)[2],
            json!({ "op": "update_item", "item": "c", "set": { "gap": 20 } })
        );
        let sound = ripple_delete(&sample(), &["s".into()]).unwrap();
        assert_eq!(
            sent(&sound)[1],
            json!({ "op": "move_item", "item": "u", "start": 20 })
        );
        assert!(delete(&sample(), &[]).is_err());
    }

    #[test]
    fn what_stands_over_later_clips_moves_with_a_ripple_delete() {
        let text = |id: &str, start: u32| json!({ "id": id, "type": "text", "text": id, "start": start, "duration": 30 });
        let board = board(json!([
            { "id": "logo", "kind": "text", "name": "Logo", "locked": true, "items": [text("fixed", 220)] },
            { "id": "titles", "kind": "text", "name": "Titles", "items": [text("gone", 40), text("over", 150)] },
            { "id": "main", "kind": "video", "name": "Footage", "role": "main", "items": [
                { "id": "a", "type": "clip", "media": "m", "in": 0, "duration": 100 },
                { "id": "b", "type": "clip", "media": "m", "in": 100, "duration": 100 },
                { "id": "c", "type": "clip", "media": "m", "in": 0, "duration": 100 },
            ]},
            { "id": "voice", "kind": "audio", "name": "Voice", "items": [
                { "id": "free", "type": "audio", "media": "m", "in": 0, "start": 210, "duration": 60 },
            ]},
        ]));
        let plan = ripple_delete(&board, &["a".into()]).unwrap();
        assert!(plan.moves_footage);
        let plan = plan.with_overlays(&board);
        let after = Board::new(&plan.made(&board).unwrap());
        let start = |id: &str| after.clip(id).unwrap().start;
        assert_eq!((start("free"), start("over")), (110.0, 50.0));
        assert_ne!(after.lane_of("over").unwrap().id(), "titles");
        assert_eq!((start("fixed"), start("gone")), (220.0, 40.0));
        assert_eq!(
            plan.note.as_deref(),
            Some("2 items stayed where they were: 1 is locked, 1 stood over a deleted clip.")
        );
    }

    #[test]
    fn closing_a_gap_takes_linked_sounds_along() {
        let plan = close_gap(&sample(), "main", "b").unwrap();
        assert_eq!(
            sent(&plan),
            json!([
                { "op": "update_item", "item": "b", "set": { "gap": null } },
                { "op": "move_item", "item": "u", "start": 100 },
            ])
        );
        let after = plan.preview(&sample());
        assert_eq!(after.clip("c").unwrap().start, 160.0);
        assert_eq!(after.clip("u").unwrap().start, 100.0);
        assert!(close_gap(&sample(), "main", "c").is_err());
    }
}

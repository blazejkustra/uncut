//! Copies of items at another place: paste, duplicate and a drag that copies.

use std::path::Path;

use uncut_core::plan::{Copied, Origin, Pasted};
use uncut_model::Id;

use super::super::board::Board;
use super::{Plan, Planned};
use crate::outlines::with_outlines;

fn put(board: &Board, pasted: Pasted) -> Planned {
    let landing = Plan::landing(board, pasted.plan)?;
    Ok(landing.moving_the_rest().selecting(pasted.items))
}

/// Items go to their own track while it is free there, else to another of its kind, else to a new
/// one. A clip of the main track goes in after the clip under the frame and the rest moves along.
pub fn paste(board: &Board, copied: &[Copied], frame: f64) -> Planned {
    put(board, board.desk().paste(copied, frame)?)
}

/// The same for items of another project. `folder` is this one's own.
pub fn paste_from(
    board: &Board,
    origin: &Origin,
    copied: &[Copied],
    folder: &Path,
    frame: f64,
) -> Planned {
    let across = with_outlines(|ruler| {
        let desk = board.desk();
        desk.paste_from(origin, copied, folder, frame, ruler)
    })?;
    let names = listed(&across.left_out);
    let why = match origin.folder == folder {
        true => "What it plays was deleted.",
        false => "It works only in the project it comes from.",
    };
    if across.pasted.items.is_empty() {
        return Err(format!("{names} can't be pasted. {why}"));
    }
    let mut plan = put(board, across.pasted)?;
    if !names.is_empty() {
        plan.note = Some(format!("Pasted without {names}. {why}").into());
    }
    Ok(plan)
}

/// "Panel", or "Panel and 3 more".
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => format!("“{only}”"),
        [first, rest @ ..] => format!("“{first}” and {} more", rest.len()),
    }
}

/// Copies right after the items themselves.
pub fn duplicate(board: &Board, ids: &[Id]) -> Planned {
    let pasted = board.desk().duplicate(ids);
    put(board, pasted.ok_or_else(|| nothing_to_copy(ids))??)
}

/// Why none of these can be copied.
pub fn nothing_to_copy(ids: &[Id]) -> String {
    let why = match ids {
        [] => "Select something first.",
        _ => "Captions follow the speech, so they can't be copied.",
    };
    why.to_string()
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
}

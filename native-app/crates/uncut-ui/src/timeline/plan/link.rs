//! Links between a picture and its sound, or any items that go together.

use uncut_model::Id;

use super::super::board::Board;
use super::{Plan, Planned};

pub fn link(board: &Board, ids: &[Id]) -> Planned {
    board.desk().link(ids).map(Plan::from)
}

pub fn unlink(board: &Board, ids: &[Id]) -> Planned {
    board.desk().unlink(ids).map(Plan::from)
}

/// Moves an item back to where it fits what it is linked to.
pub fn move_into_sync(board: &Board, id: &str) -> Planned {
    board.desk().move_into_sync(id).map(Plan::from)
}

/// This one of several recordings is heard, and the picture's own sound where it has nothing.
pub fn use_sound_of(board: &Board, items: &[Id], sound: &str) -> Planned {
    let used = board.desk().use_sound_of(items, sound)?;
    Ok(Plan {
        note: used.note.map(Into::into),
        ..used.plan.into()
    })
}

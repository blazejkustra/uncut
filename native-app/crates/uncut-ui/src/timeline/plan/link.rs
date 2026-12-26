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

//! Device frames and the footage on their screens.

use super::super::board::Board;
use super::{Plan, Planned};

pub fn set_device(board: &Board, frame: &str, device: &str) -> Planned {
    board.desk().set_device(frame, device).map(Plan::from)
}

pub fn set_screen(board: &Board, frame: &str, media: Option<&str>) -> Planned {
    board.desk().set_screen(frame, media).map(Plan::from)
}

pub fn align_screen(board: &Board, frame: &str) -> Planned {
    board.desk().align_screen(frame).map(Plan::from)
}

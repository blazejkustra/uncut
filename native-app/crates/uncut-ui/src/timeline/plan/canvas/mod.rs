//! A new shape of the canvas, planned by the core with the fonts of this process.

use uncut_core::plan::{self as core, NewSize};
#[cfg(test)]
use {std::sync::Arc, uncut_core::Timeline, uncut_model::JsonField as _};

use super::super::board::Board;
use super::Plan;
use crate::outlines::with_outlines;

pub fn resize_canvas(board: &Board, size: (f64, f64), keeps_places: bool) -> Plan {
    let size = new_size(size, keeps_places);
    with_outlines(|ruler| core::resize_canvas(&board.project, size, ruler)).into()
}

/// The same for a new copy, which starts without the locks on sections of the project.
pub fn resize_copy(board: &Board, size: (f64, f64), keeps_places: bool) -> Plan {
    let size = new_size(size, keeps_places);
    with_outlines(|ruler| core::resize_copy(&board.project, size, ruler)).into()
}

fn new_size((width, height): (f64, f64), keeps_places: bool) -> NewSize {
    NewSize {
        width,
        height,
        keeps_places,
    }
}

#[cfg(test)]
mod tests;

//! A new shape of the canvas, planned by the core with the fonts of this process.

use uncut_core::plan::{self as core, NewSize};
use uncut_model::Project;
#[cfg(test)]
use {std::sync::Arc, uncut_core::Timeline, uncut_model::JsonField as _};

use super::super::board::Board;
use super::Plan;
use crate::outlines::with_outlines;

/// What stays as it is in a new shape.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Keeps {
    /// Only the canvas changes.
    pub places: bool,
    /// Whoever is in the shots stays in the picture. None: when the shape cuts the pictures at their
    /// sides.
    pub people: Option<bool>,
}

impl Keeps {
    /// Whether whoever is in the shots is looked for in a film of this size.
    pub fn people_in(self, project: &Project, size: (f64, f64)) -> bool {
        !self.places
            && self
                .people
                .unwrap_or_else(|| core::cuts_sides(project, size))
    }

    fn reshaped(self, board: &Board, size: (f64, f64), plan: core::Plan) -> Plan {
        Plan {
            keeps_people: self.people_in(&board.project, size),
            ..plan.into()
        }
    }
}

pub fn resize_canvas(board: &Board, size: (f64, f64), keeps: Keeps) -> Plan {
    let new = new_size(size, keeps);
    let plan = with_outlines(|ruler| core::resize_canvas(&board.project, new, ruler));
    keeps.reshaped(board, size, plan)
}

/// The same for a new copy, which starts without the locks on sections of the project.
pub fn resize_copy(board: &Board, size: (f64, f64), keeps: Keeps) -> Plan {
    let new = new_size(size, keeps);
    let plan = with_outlines(|ruler| core::resize_copy(&board.project, new, ruler));
    keeps.reshaped(board, size, plan)
}

fn new_size((width, height): (f64, f64), keeps: Keeps) -> NewSize {
    NewSize {
        width,
        height,
        keeps_places: keeps.places,
    }
}

#[cfg(test)]
mod tests;

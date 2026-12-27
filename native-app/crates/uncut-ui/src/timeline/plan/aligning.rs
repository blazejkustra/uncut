//! An item against an edge or the middle of the picture.

use uncut_core::Timeline;

use super::super::board::Board;
use super::placing::{Placement, put};
use super::{Planned, placed};
use crate::outlines::outline_of;
use crate::values::{Value, read};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Centre,
    Right,
    Top,
    Middle,
    Bottom,
}

impl Side {
    pub const ALL: [Self; 6] = [
        Self::Left,
        Self::Centre,
        Self::Right,
        Self::Top,
        Self::Middle,
        Self::Bottom,
    ];
}

/// Shows the item at the playhead, or at its start while the playhead is elsewhere.
pub fn align_in_picture(board: &Board, id: &str, side: Side, frame: f64) -> Planned {
    let clip = board.at(placed(board, id)?);
    let frame = if clip.holds(frame) { frame } else { clip.start };
    let timeline = Timeline::new(&board.project);
    let outline = outline_of(&timeline, frame, id).filter(|outline| !outline.is_whole);
    let area = outline.ok_or("It fills the picture.")?.area;
    let canvas = &board.project.canvas;
    let across = |to: f64| Placement {
        x: Some(read(board, clip, Value::X, frame) + to - area.x),
        ..Placement::default()
    };
    let down = |to: f64| Placement {
        y: Some(read(board, clip, Value::Y, frame) + to - area.y),
        ..Placement::default()
    };
    let to = match side {
        Side::Left => across(0.0),
        Side::Centre => across((canvas.width - area.w) / 2.0),
        Side::Right => across(canvas.width - area.w),
        Side::Top => down(0.0),
        Side::Middle => down((canvas.height - area.h) / 2.0),
        Side::Bottom => down(canvas.height - area.h),
    };
    put(board, id, &to, frame, "Align")
}

#[cfg(test)]
mod tests {
    use uncut_model::ItemType;

    use super::super::super::board::tests::sample;
    use super::*;

    #[test]
    fn a_text_goes_to_the_middle_of_the_picture() {
        let board = sample();
        let text = board
            .clips()
            .find(|(_, clip)| clip.item.item_type == ItemType::Text)
            .map(|(_, clip)| (clip.id().to_string(), clip.start))
            .unwrap();
        let (id, start) = text;
        let plan = align_in_picture(&board, &id, Side::Centre, start).unwrap();
        let timeline = plan.made(&board).unwrap();
        let area = outline_of(&timeline, start, &id).unwrap().area;
        let middle = area.x + area.w / 2.0;
        assert!((middle - board.project.canvas.width / 2.0).abs() <= 0.5);
    }
}

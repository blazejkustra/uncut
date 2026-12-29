//! Changes of the elements of a graphic.

use serde_json::Value;
use uncut_core::edit::graphic_frame;
use uncut_model::{Item, Object};
use uncut_script::{ElementBlock, ElementChange, FoundElements, plan_element_changes};

use super::super::board::Board;
use super::super::geometry::Edge;
use super::item::single;
use super::{Planned, placed};
use crate::elements::element_of;

const GONE: &str = "That element isn't in the graphic any more.";
const FIELDS: [&str; 9] = [
    "in", "out", "hidden", "text", "color", "x", "y", "scale", "opacity",
];

/// A field set to null goes back to what the script draws. Times are the graphic's own frames.
pub fn change_element(
    board: &Board,
    id: &str,
    found: &FoundElements,
    key: &str,
    set: Object,
    verb: &str,
) -> Planned {
    let item = &board.at(placed(board, id)?).item;
    let element = element_of(found, key).ok_or(GONE)?;
    let change = ElementChange { element, set };
    let op = plan_element_changes(item, &found.elements, &[change], board.fps);
    Ok(single(op, format!("{verb} {}", element.name)))
}

pub fn reset_element(board: &Board, id: &str, found: &FoundElements, key: &str) -> Planned {
    let nothing = FIELDS.map(|field| (field.to_string(), Value::Null));
    let nothing = Object::from_iter(nothing);
    change_element(board, id, found, key, nothing, "Reset")
}

/// The new in and out of an element whose block, or one edge of it, moves by some frames.
pub fn moved_span(item: &Item, block: &ElementBlock, edge: Option<Edge>, by: f64) -> Object {
    let (from, to) = match edge {
        None => {
            let by = by.min(item.duration - block.to).max(-block.from);
            (block.from + by, block.to + by)
        }
        Some(Edge::Start) => ((block.from + by).min(block.to - 1.0).max(0.0), block.to),
        Some(Edge::End) => {
            let to = (block.to + by).max(block.from + 1.0);
            (block.from, to.min(item.duration))
        }
    };
    let last = graphic_frame(item, to - 1.0) + 1.0;
    Object::from_iter([
        ("in".to_string(), graphic_frame(item, from).into()),
        ("out".to_string(), last.into()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use uncut_model::JsonField as _;

    fn item() -> Item {
        let item = serde_json::json!({
            "id": "g", "type": "graphic", "duration": 90, "in": 10,
            "skips": [{ "at": 40, "frames": 20 }],
        });
        Item::from_value(item).unwrap()
    }

    fn times(edge: Option<Edge>, by: f64) -> (f64, f64) {
        let block = ElementBlock {
            element: 0,
            from: 30.0,
            to: 60.0,
            row: 0,
        };
        let set = moved_span(&item(), &block, edge, by);
        (set["in"].as_f64().unwrap(), set["out"].as_f64().unwrap())
    }

    #[test]
    fn a_block_keeps_its_length_and_stays_in_its_graphic() {
        assert_eq!(times(None, 5.0), (45.0, 95.0));
        assert_eq!(times(None, 500.0), (90.0, 120.0));
        assert_eq!(times(None, -500.0), (10.0, 40.0));
        assert_eq!(times(Some(Edge::Start), 500.0), (89.0, 90.0));
        assert_eq!(times(Some(Edge::End), -500.0), (40.0, 41.0));
    }
}

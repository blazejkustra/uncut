//! The named parts of a graphic: found with their times, laid out in rows, and changed one by one.
//! The changes stay on the item and the script knows nothing of them.

mod edited;
mod found;
mod plan;
mod rows;

pub use edited::{Edits, edited};
pub use found::{ElementKind, FoundElements, GraphicElement, found_elements};
pub use plan::{ElementChange, plan_element_changes, plan_element_edits};
pub use rows::{ElementBlock, element_blocks, element_span, item_frame_of};

use uncut_scene::{Node, NodeContent};

/// The first and last seconds of an element keep their pace when its length changes: how it comes
/// and goes.
const HANDLE: f64 = 0.6;

type Span = [f64; 2];

/// The moment of the script that shows at `shown` when `file` plays over `now`.
fn file_moment([a, b]: Span, [from, to]: Span, shown: f64, handle: f64) -> f64 {
    let handle = handle.min((b - a) / 3.0);
    let span = to - from;
    if span < handle * 2.0 {
        a + ((shown - from) * (b - a)) / span
    } else if shown < from + handle {
        a + (shown - from)
    } else if shown >= to - handle {
        b - (to - shown)
    } else {
        a + handle + ((shown - from - handle) * (b - a - handle * 2.0)) / (span - handle * 2.0)
    }
}

fn children(node: &Node) -> &[Node] {
    match &node.content {
        NodeContent::Group { children, .. } => children,
        NodeContent::Flex(flex) => &flex.children,
        _ => &[],
    }
}

fn children_mut(node: &mut Node) -> Option<&mut Vec<Node>> {
    match &mut node.content {
        NodeContent::Group { children, .. } => Some(children),
        NodeContent::Flex(flex) => Some(&mut flex.children),
        _ => None,
    }
}

fn is_named(node: &Node, key: &str) -> bool {
    node.id.as_deref() == Some(key)
}

use uncut_model::{GraphicElementEdit, Item};

use super::Span;
use super::found::GraphicElement;

/// Where an element is now, in the graphic's own frames.
pub fn element_span(element: &GraphicElement, edit: Option<&GraphicElementEdit>) -> Span {
    match edit.map(|edit| (edit.in_frame, edit.out_frame)) {
        Some((Some(start), Some(end))) => [start, end],
        _ => element.from,
    }
}

/// The frame of the item that shows the graphic's own frame, without what was skipped. Inside a
/// skip it is the frame right after. It may lie outside the item.
pub fn item_frame_of(item: &Item, own: f64) -> f64 {
    let mut local = own - item.in_frame.unwrap_or(0.0);
    let mut skips = item.skips.clone().unwrap_or_default();
    skips.sort_by(|a, b| a.at.total_cmp(&b.at));
    for skip in &skips {
        if local < skip.at {
            break;
        }
        local = skip.at.max(local - skip.frames);
    }
    local
}

/// An element on the timeline, in frames from the item's start, cut to the item.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementBlock {
    /// Its place in the list of elements.
    pub element: usize,
    pub from: f64,
    pub to: f64,
    pub row: usize,
}

/// Each on the first row that is free where it starts. Hidden ones and those outside the item are
/// left out.
pub fn element_blocks(item: &Item, elements: &[GraphicElement]) -> Vec<ElementBlock> {
    let edit_of = |element: &GraphicElement| item.elements.as_ref()?.get(&element.key);
    let shown = elements.iter().enumerate().filter_map(|(index, element)| {
        let edit = edit_of(element);
        if edit.is_some_and(|edit| edit.hidden == Some(true)) {
            return None;
        }
        let [start, end] = element_span(element, edit);
        let from = item_frame_of(item, start).max(0.0);
        let to = item_frame_of(item, end).min(item.duration);
        (to > from).then_some(ElementBlock {
            element: index,
            from,
            to,
            row: 0,
        })
    });
    let mut blocks: Vec<ElementBlock> = shown.collect();
    blocks.sort_by(|a, b| a.from.total_cmp(&b.from).then(b.to.total_cmp(&a.to)));
    let mut ends: Vec<f64> = Vec::new();
    for block in &mut blocks {
        block.row = match ends.iter().position(|end| *end <= block.from) {
            Some(free) => free,
            None => {
                ends.push(0.0);
                ends.len() - 1
            }
        };
        ends[block.row] = block.to;
    }
    blocks
}

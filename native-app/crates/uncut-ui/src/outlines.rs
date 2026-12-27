//! Where the items are in the picture, as the renderer lays them out.

use std::cell::RefCell;

use uncut_core::Timeline;
use uncut_engine::{Outline, Outlines};

thread_local! {
    /// Made at the first question, since it reads the fonts.
    static READER: RefCell<Option<Outlines>> = const { RefCell::new(None) };
}

/// Of everything that shows at a frame, the lowest first.
pub fn outlines_at(timeline: &Timeline, frame: f64) -> Vec<Outline> {
    READER.with_borrow_mut(|reader| {
        let reader = reader.get_or_insert_with(Outlines::default);
        reader.at(timeline, frame.floor())
    })
}

pub fn outline_of(timeline: &Timeline, frame: f64, id: &str) -> Option<Outline> {
    let mut outlines = outlines_at(timeline, frame).into_iter();
    outlines.find(|outline| outline.item == id)
}

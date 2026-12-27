//! Where the items are in the picture, as the renderer lays them out.

use std::cell::RefCell;

use uncut_core::Timeline;
use uncut_engine::{Letters, Outline, Outlines};

thread_local! {
    /// Made at the first question, since it reads the fonts.
    static READER: RefCell<Option<Outlines>> = const { RefCell::new(None) };
}

/// Of everything that shows at a frame, the lowest first.
pub fn outlines_at(timeline: &Timeline, frame: f64) -> Vec<Outline> {
    read(|reader| reader.at(timeline, frame.floor()))
}

/// Of a text that shows at the frame.
pub fn letters_of(timeline: &Timeline, frame: f64, id: &str) -> Option<Letters> {
    read(|reader| reader.letters(timeline, frame.floor(), id))
}

/// A smaller size for a text that has a word that goes on in the next line.
pub fn whole_words_size(timeline: &Timeline, id: &str) -> Option<f64> {
    read(|reader| reader.whole_words_size(timeline, id))
}

fn read<T>(read: impl FnOnce(&mut Outlines) -> T) -> T {
    READER.with_borrow_mut(|reader| read(reader.get_or_insert_with(Outlines::default)))
}

pub fn outline_of(timeline: &Timeline, frame: f64, id: &str) -> Option<Outline> {
    let mut outlines = outlines_at(timeline, frame).into_iter();
    outlines.find(|outline| outline.item == id)
}

//! Texts: their looks, where they are and how their markup counts.

mod decor;
mod look;
pub(crate) mod markup;
mod placement;

pub use decor::TextDecor;
pub use look::{Align, Background, Shadow, Stroke, TextLook, house_font, look_of_preset};
pub use markup::{character_count, reworded, without_marks, word_count};
pub use placement::{TextPlacement, look_of, safe_margin};

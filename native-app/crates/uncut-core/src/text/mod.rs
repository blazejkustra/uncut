//! Texts: their looks, where they are and how their markup counts.

mod decor;
mod look;
pub(crate) mod markup;
mod placement;
mod shipped;

pub use decor::TextDecor;
pub use look::{Align, Background, Shadow, Stroke, TextLook, house_font, look_of_preset};
pub use markup::{character_count, reworded, without_marks, word_count};
pub use placement::{TextPlacement, look_of, safe_margin};
pub use shipped::{
    SHIPPED_MONO, SHIPPED_SANS, TEXT_LOOKS, font_of, has_another_look, has_shipped_fonts,
    instead_of_system, name_font_of_look, name_shipped_font, name_shipped_font_in,
    name_shipped_fonts,
};

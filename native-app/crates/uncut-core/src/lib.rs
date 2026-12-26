//! What a project looks like at a frame, in numbers: where items are, what shows, in which box and
//! with which motion. It reads no file and no clock.

mod builtin;
pub mod captions;
pub mod clip_box;
pub mod component;
pub mod effects;
pub mod keys;
mod layout;
pub mod links;
pub mod moves;
pub mod source;
mod span;
pub mod text;
mod timeline;
pub mod transcript;
pub mod transition;

pub use layout::Layout;
pub use span::Span;
pub use timeline::{Timeline, Visual};

//! What a project looks and sounds like at a frame, in numbers: where items are, what shows, in which
//! box and with which motion, what is heard and how loud. It reads no file and no clock.

pub mod arrange;
mod builtin;
pub mod captions;
pub mod clip_box;
pub mod component;
pub mod edit;
pub mod effects;
pub mod ended;
pub mod few;
pub mod inside;
pub mod interchange;
pub mod keys;
mod layout;
pub mod library;
pub mod links;
pub mod moves;
pub mod nesting;
mod origin;
mod params;
pub mod people;
pub mod plan;
pub mod release;
pub mod review;
pub mod same_sound;
pub mod scaling;
pub mod sound;
pub mod source;
mod span;
pub mod subtitles;
pub mod text;
mod timeline;
pub mod transcript;
pub mod transition;
pub mod vision;
pub mod words;

pub use edit::{Actor, Base, EditError, apply_edit};
pub use layout::Layout;
pub use nesting::flatten_sequences;
pub use origin::Origin;
pub use sound::{Audible, DuckCurve, Envelope, duck_curves};
pub use span::Span;
pub use timeline::{Playing, Timeline, Visual};

//! Lines of a shell: their commands and words, what they destroy and whether they only read.

mod copy;
mod destructive;
mod filters;
mod plain;
mod reads;
mod words;

pub use destructive::destructive;
pub use reads::{Zones, not_reads, pinned_to_project};
pub use words::{is_simple, segments, simple, words};

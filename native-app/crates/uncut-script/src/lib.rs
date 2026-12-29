//! Graphics written in JavaScript: a sandbox that turns a script and a moment into drawing nodes.

mod color;
mod decode;
mod elements;
mod error;
mod folder;
mod host;
mod purity;
mod sandbox;
mod script;

pub use color::parse_color;
pub use decode::Element;
pub use elements::{
    Edits, ElementBlock, ElementChange, ElementKind, FoundElements, GraphicElement, element_blocks,
    element_span, found_elements, item_frame_of, plan_element_changes, plan_element_edits,
};
pub use error::ScriptError;
pub use folder::{Folder, MAX_SCRIPT_BYTES};
pub use purity::check;
pub use script::{Drawn, Graphic, Patience, Script, SharedResolver, Surroundings};

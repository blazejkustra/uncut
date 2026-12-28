//! The project format: its types, its edit ops, module manifests, and validation with the texts
//! agents and the TypeScript app know.

mod fields;
mod file_writer;
mod folder;
mod module;
mod nesting;
mod op;
pub mod patch;
mod problem;
mod project;
pub mod schema;
pub mod shader;
pub mod speed;
pub mod timeline;
pub mod transition;
mod validate;

pub use fields::{FieldError, JsonField, KeyOrder};
pub use file_writer::FileWriter;
pub use folder::{FolderId, is_same_folder};
pub use module::{Module, ModuleError, Modules, TransitionLimits};
pub use nesting::{sequence_length, sequence_timeline};
pub use op::*;
pub use problem::Problem;
pub use project::*;
pub use uncut_compat::json::Object;
pub use validate::{
    look_problems, validate_change, validate_module, validate_ops, validate_project, validate_rules,
};

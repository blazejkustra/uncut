use std::path::PathBuf;
use std::sync::Arc;

use uncut_core::plan::{NewSize, Plan};
use uncut_model::Project;
use uncut_protocol::Answer;

/// Films in another shape, as the user's New format makes them.
pub trait Formats: Send + Sync {
    /// The new canvas and everything on it. Without ops the film has that size already.
    fn resized(&self, project: &Arc<Project>, size: NewSize) -> Plan;

    /// Makes a copy of the open project beside it, and gives its folder. The project stays open.
    fn copy(&self, opening: u64, label: String, size: NewSize) -> Answer<PathBuf>;
}

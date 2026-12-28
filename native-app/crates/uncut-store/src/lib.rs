//! The files Uncut keeps: a project's folder with its lock and history, and the app's own settings
//! and recent projects. Same formats as the TypeScript app.

mod atomic;
mod clock;
mod copy;
mod error;
mod explained;
mod file_lock;
mod handover;
pub mod history;
mod in_project;
mod open_project;
mod outside;
mod pending;
mod projects;
mod recents;
mod recovery;
mod secrets;
pub mod session;
mod settings;
mod sync;

pub use atomic::write_atomic;
pub use clock::{iso, iso_now};
pub use copy::CopyFormat;
pub use error::{ProjectError, Reason};
pub use file_lock::FileLock;
pub use handover::is_wanted;
pub use in_project::{
    LeadsOut, check_chosen_place, folder_in_project, new_file_in_project, place_in_project,
    write_in_project,
};
pub use open_project::{HistoryEntry, Loaded, OpenProject, Restored};
pub use outside::outside_lines;
pub use projects::{NewProject, Projects, format_note};
pub use recents::{RecentProject, Recents};
pub use recovery::{Broken, explain};
pub use secrets::{Secret, SecretPlace, SecretProblem, SecretStore, SecretsInMemory};
pub use session::EditingSession;
pub use settings::{InstallKind, PluginApproval, PluginInstall, Settings, SettingsError};

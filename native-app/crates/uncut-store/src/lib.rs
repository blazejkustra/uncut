//! The files Uncut keeps: a project's folder with its lock and history, and the app's own settings
//! and recent projects. Same formats as the TypeScript app.

mod atomic;
mod clock;
mod copy;
mod error;
mod file_lock;
pub mod history;
mod open_project;
mod outside;
mod pending;
mod projects;
mod recents;
mod secrets;
pub mod session;
mod settings;

pub use atomic::write_atomic;
pub use clock::{iso, iso_now};
pub use copy::CopyFormat;
pub use error::{ProjectError, Reason};
pub use file_lock::FileLock;
pub use open_project::{HistoryEntry, Loaded, OpenProject, Restored};
pub use outside::outside_lines;
pub use projects::{NewProject, Projects};
pub use recents::{RecentProject, Recents};
pub use secrets::{Secret, SecretFile, SecretPlace, SecretProblem, SecretStore, SecretsInMemory};
pub use session::EditingSession;
pub use settings::{InstallKind, PluginApproval, PluginInstall, Settings, SettingsError};

//! The service layer: everything the window, a remote client and agents ask of the open project.
//! `Service` runs it, `Service::client` asks it from the same process, and `Service::listen` lets
//! others ask over the network.

mod agents;
mod analyses;
pub mod cli;
mod exports;
mod footage;
mod http;
mod imports;
mod levels;
mod library;
mod methods;
mod modules;
mod pairing;
mod paths;
mod posters;
mod refusals;
mod service;
mod subtitles;

pub use exports::run_as_export_worker;
pub use footage::Footage;
pub use http::{Access, Listening};
pub use library::ProjectFiles;
pub use modules::modules;
pub use service::{Options, Service};
pub use uncut_agent::environment::Variables;
pub use uncut_agent::run_as_mcp_bridge;

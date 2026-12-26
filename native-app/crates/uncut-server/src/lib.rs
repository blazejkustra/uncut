//! The service layer: everything the window, a remote client and agents ask of the open project.
//! `Service` runs it, `Service::client` asks it from the same process, and `Service::listen` lets
//! others ask over the network.

pub mod cli;
mod exports;
mod http;
mod imports;
mod library;
mod methods;
mod modules;
mod pairing;
mod posters;
mod refusals;
mod service;

pub use exports::run_as_export_worker;
pub use http::{Access, Listening};
pub use library::ProjectFiles;
pub use modules::modules;
pub use service::{Options, Service};

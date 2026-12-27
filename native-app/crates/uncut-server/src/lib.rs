//! The service layer: everything the window, a remote client and agents ask of the open project.
//! `Service` runs it, `Service::client` asks it from the same process, and `Service::listen` lets
//! others ask over the network.

mod agents;
mod analyses;
mod brand;
mod capture;
pub mod cli;
mod copies;
mod exports;
mod files;
mod footage;
mod footage_search;
mod generate;
mod heard_sounds;
mod http;
mod imports;
mod levels;
mod library;
mod library_pictures;
mod link_imports;
mod liveness;
mod methods;
mod mix_levels;
mod modules;
mod pairing;
mod paths;
mod plugins;
mod posters;
mod recent_media;
mod refusals;
mod relink;
pub mod remote;
mod server_log;
mod service;
mod setup;
mod sounds;
mod subtitles;
mod templates;
mod timelines;
mod uploads;
mod vision;
mod whole_files;

pub use exports::run_as_export_worker;
pub use footage::Footage;
pub use generate::KeyPlace;
pub use heard_sounds::HeardSounds;
pub use http::{Access, Listening};
pub use library::ProjectFiles;
pub use library_pictures::LibraryPictures;
pub use modules::modules;
pub use service::{Options, Service};
pub use sounds::SoundPlaces;
pub use uncut_agent::environment::Variables;
pub use uncut_agent::run_as_mcp_bridge;
pub use uncut_plugins::generators::Addresses as ServiceAddresses;
pub use uncut_plugins::{Places as PluginPlaces, Starter, write_starter};

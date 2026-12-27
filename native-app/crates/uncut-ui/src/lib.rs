//! The interface. GPUI's types stay inside this crate.
#![recursion_limit = "256"]

pub mod agent;
mod app;
mod assets;
mod clipboard;
mod commands;
mod desk;
#[cfg(feature = "driver")]
pub mod driver;
mod exports;
pub mod host;
mod imports;
mod keymap;
mod layout;
mod making;
mod mixer;
mod names;
mod number;
mod parts;
mod pictures;
pub mod preferences;
mod session;
mod settings;
pub mod setup;
mod shell;
mod stage;
mod theme;
mod timeline;
mod transport;
mod values;
pub mod when;

pub use app::{Options, run};

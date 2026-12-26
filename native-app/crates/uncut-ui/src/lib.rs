//! The interface. GPUI's types stay inside this crate.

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
mod keymap;
mod layout;
mod mixer;
mod number;
mod parts;
mod pictures;
mod session;
mod shell;
mod stage;
mod theme;
mod timeline;
mod transport;
mod values;
mod when;

pub use app::{Options, run};

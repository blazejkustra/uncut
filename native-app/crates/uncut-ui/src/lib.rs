//! The interface. GPUI's types stay inside this crate.
#![recursion_limit = "256"]

pub mod agent;
mod analyses;
mod app;
mod assets;
mod clipboard;
mod commands;
mod copies;
mod desk;
#[cfg(feature = "driver")]
pub mod driver;
mod elements;
mod exports;
mod finder;
pub mod host;
mod imports;
mod keymap;
mod kits;
mod layout;
mod left_out;
mod loudness;
mod making;
mod menus;
mod mixer;
mod names;
mod number;
mod outlines;
mod parts;
mod pictures;
pub mod preferences;
mod recording;
mod seen;
mod session;
mod settings;
pub mod setup;
mod shell;
mod slip;
mod sounds;
mod stage;
mod stills;
mod theme;
mod timeline;
mod tool_keys;
mod transport;
mod values;
pub mod when;
mod words;

pub use app::{Options, run};

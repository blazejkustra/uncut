//! One program for the tests of this crate: each program more takes over 100 MB and its own linking.

mod agent_brand;
mod agent_critic;
mod agent_graphics;
mod agent_plans;
mod agent_processes;
mod agent_tools;
mod analysis;
mod attacks;
mod brand;
mod copies;
mod drawn_copies;
mod exports;
mod footage_search;
mod headless;
mod heard_sounds;
mod history;
mod library;
mod link_imports;
mod loudness;
mod mix_levels;
mod plugins;
mod recent_media;
mod relink;
mod remote;
mod remote_client;
mod seen;
mod setup;
mod subtitles;
mod telemetry;
mod templates;
#[cfg(target_os = "macos")]
mod voices;
mod watcher;

#[path = "../support/mod.rs"]
mod support;

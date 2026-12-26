//! Everything that needs macOS.
#![cfg(target_os = "macos")]

pub mod decode;
pub mod import;
mod metal;
pub mod output;
pub mod sound;
mod still;
pub mod window;

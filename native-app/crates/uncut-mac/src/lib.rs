//! Everything that needs macOS.
#![cfg(target_os = "macos")]

mod awake;
pub mod decode;
pub mod encode;
pub mod import;
mod metal;
pub mod output;
mod platform;
pub mod sound;
mod still;
pub mod viewer;
pub mod window;

pub use awake::KeepAwake;
pub use platform::platform;
pub use viewer::window_host;

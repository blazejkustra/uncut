//! Everything that needs macOS.
#![cfg(target_os = "macos")]

mod awake;
mod bin;
pub mod capture;
pub mod decode;
mod dock;
pub mod encode;
pub mod import;
mod keychain;
mod metal;
pub mod output;
mod platform;
pub mod sound;
mod still;
pub mod viewer;
pub mod vision;
pub mod window;

pub use awake::KeepAwake;
pub use bin::move_to_bin;
pub use dock::set_dock_progress;
pub use keychain::Keychain;
pub use platform::platform;
pub use viewer::window_host;

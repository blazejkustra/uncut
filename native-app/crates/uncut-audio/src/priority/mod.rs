//! How urgently the system runs the thread that mixes. Late, it is heard.

#[cfg(any(target_os = "macos", test))]
mod budget;
#[cfg(target_os = "macos")]
mod mac;

#[cfg(target_os = "macos")]
pub use mac::{Urgency, keep_up_with_sound};

/// The thread has the priority of any other.
#[cfg(not(target_os = "macos"))]
pub struct Urgency;

#[cfg(not(target_os = "macos"))]
impl Urgency {
    pub fn claim() -> Self {
        Self
    }

    pub fn begin(&mut self) {}
    pub fn go_on(&mut self) {}
    pub fn rest(&mut self) {}

    pub fn has_spare(&self) -> bool {
        true
    }
}

#[cfg(not(target_os = "macos"))]
pub fn keep_up_with_sound() {}

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::Part;

/// What a take that is being prepared waits for. Whoever prepares it and whoever watches share one.
#[derive(Clone, Default)]
pub struct Waits(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    part: Option<Part>,
    is_given_up: bool,
}

impl Waits {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set(&self, part: Option<Part>) {
        self.state().part = part;
    }

    /// The part whose device hasn't sent anything yet.
    pub fn part(&self) -> Option<Part> {
        self.state().part
    }

    /// Nobody wants the take any more.
    pub fn give_up(&self) {
        self.state().is_given_up = true;
    }

    pub fn is_given_up(&self) -> bool {
        self.state().is_given_up
    }
}

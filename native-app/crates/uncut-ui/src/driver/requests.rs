//! Knows what the window asked of the service, so that the driver waits for the answers.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use uncut_protocol::{Answer, Client, Payload, Refusal, Subscription, Wire};

/// Requests a person sees the answer of at once. The others are jobs with a progress of their own.
const QUICK: [&str; 4] = ["project.", "history.", "recents.", "keys."];

static ON_THEIR_WAY: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn all() -> MutexGuard<'static, Vec<&'static str>> {
    ON_THEIR_WAY.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn on_their_way() -> Vec<&'static str> {
    all().clone()
}

struct Asked(&'static str);

impl Asked {
    fn new(name: &'static str) -> Self {
        all().push(name);
        Self(name)
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        let mut all = all();
        if let Some(index) = all.iter().position(|name| *name == self.0) {
            all.swap_remove(index);
        }
    }
}

pub struct Watched(pub Arc<dyn Client>);

impl Client for Watched {
    fn call_any(&self, wire: Wire, input: Payload) -> Answer<Payload> {
        let is_quick = QUICK.iter().any(|start| wire.name.starts_with(start));
        let asked = is_quick.then(|| Asked::new(wire.name));
        let answer = self.0.call_any(wire, input);
        Box::pin(async move {
            let answer = answer.await;
            drop(asked);
            answer
        })
    }

    fn subscribe_any(
        &self,
        wire: Wire,
        input: Payload,
        event: Box<dyn Fn(Result<Payload, Refusal>) + Send + Sync>,
    ) -> Subscription {
        self.0.subscribe_any(wire, input, event)
    }
}

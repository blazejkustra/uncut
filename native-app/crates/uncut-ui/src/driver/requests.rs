//! Counts what the window asked of the service, so that the driver waits for the answers.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use uncut_protocol::{Answer, Client, Payload, Refusal, Subscription, Wire};

/// Requests a person sees the answer of at once. The others are jobs with a progress of their own.
const QUICK: [&str; 4] = ["project.", "history.", "recents.", "keys."];

static ON_THEIR_WAY: AtomicUsize = AtomicUsize::new(0);

pub fn are_on_their_way() -> bool {
    ON_THEIR_WAY.load(Ordering::Acquire) > 0
}

struct Asked;

impl Asked {
    fn new() -> Self {
        ON_THEIR_WAY.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        ON_THEIR_WAY.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct Watched(pub Arc<dyn Client>);

impl Client for Watched {
    fn call_any(&self, wire: Wire, input: Payload) -> Answer<Payload> {
        let is_quick = QUICK.iter().any(|start| wire.name.starts_with(start));
        let asked = is_quick.then(Asked::new);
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

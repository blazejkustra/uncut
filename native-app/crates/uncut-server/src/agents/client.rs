use std::sync::{Arc, OnceLock, Weak};

use uncut_agent::hosts::{InstalledSkill, InstalledSkills};
use uncut_protocol::{Answer, Client, Payload, Refusal, Subscription, Wire};

use crate::service::{Core, LocalClient};
use crate::{plugins, refusals};

/// Asks the service that the agents are a part of. It doesn't keep the service alive.
#[derive(Default)]
pub(super) struct LateClient(OnceLock<Weak<Core>>);

impl LateClient {
    pub fn connect(&self, core: &Arc<Core>) {
        let _ = self.0.set(Arc::downgrade(core));
    }

    fn local(&self) -> Option<LocalClient> {
        self.0.get()?.upgrade().map(LocalClient::new)
    }
}

impl InstalledSkills for LateClient {
    fn installed(&self) -> Answer<Vec<InstalledSkill>> {
        let Some(core) = self.0.get().and_then(Weak::upgrade) else {
            return Box::pin(async { Err(refusals::closing()) });
        };
        plugins::ask(&core, async |plugins| {
            let skills = plugins.skills().await.into_iter();
            let told = skills.map(|skill| InstalledSkill {
                name: skill.name,
                description: skill.description,
            });
            Ok(told.collect())
        })
    }
}

impl Client for LateClient {
    fn call_any(&self, wire: Wire, input: Payload) -> Answer<Payload> {
        match self.local() {
            Some(client) => client.call_any(wire, input),
            None => Box::pin(async { Err(refusals::closing()) }),
        }
    }

    fn subscribe_any(
        &self,
        wire: Wire,
        input: Payload,
        event: Box<dyn Fn(Result<Payload, Refusal>) + Send + Sync>,
    ) -> Subscription {
        match self.local() {
            Some(client) => client.subscribe_any(wire, input, event),
            None => {
                event(Err(refusals::closing()));
                Subscription(None)
            }
        }
    }
}

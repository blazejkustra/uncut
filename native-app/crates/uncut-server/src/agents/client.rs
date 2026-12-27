use std::sync::{Arc, OnceLock, Weak};

use uncut_agent::hosts::{InstalledSkill, InstalledSkills};
use uncut_protocol::{Answer, Client, Payload, Refusal, Subscription, Wire};

use crate::refusals;
use crate::service::{Core, LocalClient};

/// Asks the service that the agents are a part of. It doesn't keep the service alive.
#[derive(Default)]
pub(super) struct LateClient(OnceLock<Weak<Core>>);

impl LateClient {
    pub fn connect(&self, core: &Arc<Core>) {
        let _ = self.0.set(Arc::downgrade(core));
    }

    pub fn core(&self) -> Result<Arc<Core>, Refusal> {
        let core = self.0.get().and_then(Weak::upgrade);
        core.ok_or_else(refusals::closing)
    }

    /// Runs with the service on its own threads.
    pub fn with_core<T, F>(&self, work: impl FnOnce(Arc<Core>) -> F) -> Answer<T>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, Refusal>> + Send + 'static,
    {
        let core = match self.core() {
            Ok(core) => core,
            Err(refusal) => return Box::pin(async { Err(refusal) }),
        };
        let runtime = core.runtime.clone();
        let working = runtime.spawn(work(core));
        Box::pin(async move { working.await.map_err(|_| refusals::closing())? })
    }

    fn local(&self) -> Option<LocalClient> {
        self.core().ok().map(LocalClient::new)
    }
}

impl InstalledSkills for LateClient {
    fn installed(&self) -> Answer<Vec<InstalledSkill>> {
        self.with_core(async |core| {
            let skills = core.plugins.skills().await.into_iter();
            let told = skills.map(|skill| InstalledSkill {
                name: skill.name,
                title: skill.title,
                description: skill.description,
                instructions: skill.instructions,
                plugin: skill.plugin_name,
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

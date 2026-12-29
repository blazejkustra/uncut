use std::future::poll_fn;
use std::sync::Arc;

use tokio::runtime::Handle;
use tokio::sync::Notify;
use uncut_protocol::{Answer, Client, Payload, Refusal, Subscription, Wire};

use super::{Core, Events};
use crate::methods::{self, Kind};

/// The service in the same process: typed values go in and come out as they are.
pub(crate) struct LocalClient(Arc<Core>);

type Tell = Box<dyn Fn(Result<Payload, Refusal>) + Send + Sync>;

impl LocalClient {
    pub fn new(core: Arc<Core>) -> Self {
        Self(core)
    }
}

impl Client for LocalClient {
    fn call_any(&self, wire: Wire, input: Payload) -> Answer<Payload> {
        match methods::find(wire.name).map(|method| method.kind) {
            Some(Kind::Call(call)) => on_runtime(self.0.runtime.clone(), call(&self.0, input)),
            _ => refused(Refusal::not_available(wire.name)),
        }
    }

    fn subscribe_any(&self, wire: Wire, _input: Payload, event: Tell) -> Subscription {
        let Some(Kind::Feed(listen)) = methods::find(wire.name).map(|method| method.kind) else {
            event(Err(Refusal::not_available(wire.name)));
            return Subscription(None);
        };
        let wake = Arc::new(Notify::new());
        let events = listen(&self.0, Arc::clone(&wake));
        let telling = self.0.runtime.spawn(tell_all(events, wake, event));
        Subscription(Some(Box::new(move || telling.abort())))
    }
}

/// An answer may start more work on the runtime, and whoever waits for it can be a thread without
/// one, as the window's is.
fn on_runtime<T: 'static>(runtime: Handle, mut answer: Answer<T>) -> Answer<T> {
    Box::pin(poll_fn(move |context| {
        let _inside = runtime.enter();
        answer.as_mut().poll(context)
    }))
}

async fn tell_all(events: Box<dyn Events>, wake: Arc<Notify>, event: Tell) {
    loop {
        while let Some(value) = events.take() {
            event(Ok(value));
        }
        wake.notified().await;
    }
}

fn refused(refusal: Refusal) -> Answer<Payload> {
    Box::pin(async move { Err(refusal) })
}

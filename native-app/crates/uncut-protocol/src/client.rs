//! How the interface reaches the service layer: in process in the Mac app, over WebSocket for a
//! remote server.

use std::any::Any;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

pub trait Method: Send + Sync + 'static {
    /// As on the wire, `project.open`.
    const NAME: &'static str;
    type Input: Serialize + DeserializeOwned + Send + 'static;
    type Output: Serialize + DeserializeOwned + Send + 'static;
}

/// A method that sends events until it is dropped.
pub trait Feed: Send + Sync + 'static {
    const NAME: &'static str;
    type Input: Serialize + DeserializeOwned + Send + 'static;
    type Event: Serialize + DeserializeOwned + Send + 'static;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub reason: String,
    pub message: String,
    pub details: Value,
}

impl Refusal {
    pub fn new(reason: &str, message: impl Into<String>) -> Self {
        Self {
            reason: reason.to_string(),
            message: message.into(),
            details: Value::Null,
        }
    }
}

pub type Answer<T> = Pin<Box<dyn Future<Output = Result<T, Refusal>> + Send>>;
pub type Payload = Box<dyn Any + Send>;

/// How a payload of unknown type goes over a wire. Made by `call` and `subscribe`.
#[derive(Clone, Copy)]
pub struct Wire {
    pub name: &'static str,
    pub encode: fn(Payload) -> Value,
    pub decode: fn(Value) -> Result<Payload, String>,
}

pub trait Client: Send + Sync {
    fn call_any(&self, wire: Wire, input: Payload) -> Answer<Payload>;
    /// Events in order, from any thread. A slow receiver of a snapshot stream gets the newest.
    fn subscribe_any(
        &self,
        wire: Wire,
        input: Payload,
        event: Box<dyn Fn(Result<Payload, Refusal>) + Send + Sync>,
    ) -> Subscription;
}

/// Ends the stream when dropped.
pub struct Subscription(pub Option<Box<dyn FnOnce() + Send>>);

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(end) = self.0.take() {
            end();
        }
    }
}

pub fn call<M: Method>(client: &Arc<dyn Client>, input: M::Input) -> Answer<M::Output> {
    let answer = client.call_any(wire::<M::Input, M::Output>(M::NAME), Box::new(input));
    Box::pin(async move { answer.await.and_then(|payload| typed(M::NAME, payload)) })
}

pub fn subscribe<F: Feed>(
    client: &Arc<dyn Client>,
    input: F::Input,
    event: impl Fn(Result<F::Event, Refusal>) + Send + Sync + 'static,
) -> Subscription {
    client.subscribe_any(
        wire::<F::Input, F::Event>(F::NAME),
        Box::new(input),
        Box::new(move |payload| event(payload.and_then(|payload| typed(F::NAME, payload)))),
    )
}

fn wire<I, O>(name: &'static str) -> Wire
where
    I: Serialize + Send + 'static,
    O: DeserializeOwned + Send + 'static,
{
    Wire {
        name,
        encode: encode::<I>,
        decode: decode::<O>,
    }
}

fn encode<T: Serialize + 'static>(payload: Payload) -> Value {
    payload
        .downcast::<T>()
        .ok()
        .and_then(|payload| serde_json::to_value(*payload).ok())
        .unwrap_or(Value::Null)
}

fn decode<T: DeserializeOwned + Send + 'static>(value: Value) -> Result<Payload, String> {
    serde_json::from_value::<T>(value)
        .map(|payload| Box::new(payload) as Payload)
        .map_err(|error| error.to_string())
}

fn typed<T: 'static>(name: &str, payload: Payload) -> Result<T, Refusal> {
    payload
        .downcast::<T>()
        .map(|payload| *payload)
        .map_err(|_| {
            Refusal::new(
                "internal",
                format!("{name} answered with a value of another type"),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Double;
    impl Method for Double {
        const NAME: &'static str = "test.double";
        type Input = u32;
        type Output = u32;
    }

    struct Count;
    impl Feed for Count {
        const NAME: &'static str = "test.count";
        type Input = u32;
        type Event = u32;
    }

    /// Sends everything through JSON, as a remote client does.
    struct OverJson(Arc<AtomicBool>);

    impl Client for OverJson {
        fn call_any(&self, wire: Wire, input: Payload) -> Answer<Payload> {
            let sent = (wire.encode)(input).as_u64().unwrap();
            Box::pin(async move {
                match wire.name {
                    "test.double" => Ok((wire.decode)(Value::from(sent * 2)).unwrap()),
                    _ => Ok(Box::new("text") as Payload),
                }
            })
        }

        fn subscribe_any(
            &self,
            wire: Wire,
            input: Payload,
            event: Box<dyn Fn(Result<Payload, Refusal>) + Send + Sync>,
        ) -> Subscription {
            let until = (wire.encode)(input).as_u64().unwrap();
            (0..until)
                .for_each(|n| event((wire.decode)(Value::from(n)).map_err(|_| unreachable!())));
            let ended = self.0.clone();
            Subscription(Some(Box::new(move || ended.store(true, Ordering::Relaxed))))
        }
    }

    fn wait<T>(answer: Answer<T>) -> Result<T, Refusal> {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let mut answer = answer;
        match answer.as_mut().poll(&mut context) {
            std::task::Poll::Ready(result) => result,
            std::task::Poll::Pending => panic!("the test client answers at once"),
        }
    }

    #[test]
    fn typed_calls_survive_the_wire() {
        let client: Arc<dyn Client> = Arc::new(OverJson(Arc::default()));
        assert_eq!(wait(call::<Double>(&client, 21)), Ok(42));
    }

    #[test]
    fn a_stream_ends_when_its_subscription_is_dropped() {
        let ended = Arc::new(AtomicBool::new(false));
        let client: Arc<dyn Client> = Arc::new(OverJson(ended.clone()));
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = seen.clone();
        let subscription = subscribe::<Count>(&client, 3, move |event| {
            kept.lock().unwrap().push(event.unwrap());
        });
        assert_eq!(*seen.lock().unwrap(), [0, 1, 2]);
        assert!(!ended.load(Ordering::Relaxed));
        drop(subscription);
        assert!(ended.load(Ordering::Relaxed));
    }
}

//! How the interface reaches the service layer: in process in the Mac app, over WebSocket for a
//! remote server.

use std::any::Any;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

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

/// One thing wrong with a project or an edit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub code: String,
    pub path: String,
    pub message: String,
}

/// The reason and the text are those of the TypeScript app. An error that has no reason there has
/// its tag here (`EditRefused`).
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub reason: String,
    pub message: String,
    /// The other fields of the error, as on the wire.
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

    /// The error of a method this version doesn't have.
    pub fn not_available(method: &str) -> Self {
        let message = format!("{method} isn't available in this version of Uncut.");
        Self {
            details: json!({ "_tag": "NotAvailable" }),
            ..Self::new("not-available", message)
        }
    }

    /// What is wrong with the project or the edit, one by one.
    pub fn issues(&self) -> Vec<Issue> {
        let details = self.details.get("details").and_then(Value::as_array);
        let details = details.into_iter().flatten();
        details
            .filter_map(|issue| Issue::deserialize(issue).ok())
            .collect()
    }

    pub fn to_wire(&self) -> Value {
        let empty = Map::new();
        let details = self.details.as_object().unwrap_or(&empty);
        let tag = details.get(TAG).and_then(Value::as_str);
        let tag = tag.unwrap_or("Refusal");
        let mut wire = Map::new();
        wire.insert(TAG.to_string(), tag.into());
        if self.reason != tag {
            wire.insert("reason".to_string(), self.reason.clone().into());
        }
        wire.insert("message".to_string(), self.message.clone().into());
        let others = details.iter().filter(|(name, _)| *name != TAG);
        wire.extend(others.map(|(name, value)| (name.clone(), value.clone())));
        Value::Object(wire)
    }

    pub fn from_wire(wire: Value) -> Self {
        let Value::Object(mut fields) = wire else {
            return Self::new("unknown", wire.to_string());
        };
        let mut take = |name: &str| match fields.shift_remove(name) {
            Some(Value::String(text)) => Some(text),
            _ => None,
        };
        let reason = take("reason");
        let message = take("message").unwrap_or_default();
        let tag = fields.get(TAG).and_then(Value::as_str);
        let reason = reason.or(tag.map(str::to_string));
        Self {
            reason: reason.unwrap_or_else(|| "unknown".to_string()),
            message,
            details: Value::Object(fields),
        }
    }
}

const TAG: &str = "_tag";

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
    fn a_refusal_goes_over_the_wire_as_the_error_of_today() {
        let wire = json!({
            "_tag": "ProjectError", "reason": "invalid", "message": "Not a project",
            "dir": "/a", "details": [{ "code": "schema", "path": "/tracks", "message": "must be array" }],
        });
        let refusal = Refusal::from_wire(wire.clone());
        assert_eq!(refusal.reason, "invalid");
        assert_eq!(refusal.issues()[0].path, "/tracks");
        assert_eq!(refusal.to_wire(), wire);
    }

    #[test]
    fn an_error_without_a_reason_keeps_that_on_the_wire() {
        let wire = json!({ "_tag": "EditRefused", "message": "No", "details": [] });
        let refusal = Refusal::from_wire(wire.clone());
        assert_eq!(refusal.reason, "EditRefused");
        assert_eq!(refusal.to_wire(), wire);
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

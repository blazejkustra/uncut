//! The methods of a service on another computer. A connection that is lost comes back by itself,
//! and every stream begins again with the whole state.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, oneshot};
use uncut_protocol::{Answer, Client, Payload, Refusal, Subscription, Wire};

use super::Place;
use super::line::{Call, Follower, Line, Order};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    Connected,
    /// It tries again until it is dropped.
    Lost {
        why: String,
    },
}

type Tell = Box<dyn Fn(Status) + Send + Sync>;

pub struct RemoteClient {
    orders: mpsc::UnboundedSender<Order>,
    last_id: AtomicU64,
    /// Ends with the client.
    runtime: Option<Runtime>,
}

impl RemoteClient {
    /// Tells every change of the connection from a thread of its own.
    pub fn connect(place: Place, app: &str, tell: Tell) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("uncut-remote")
            .enable_all()
            .build()?;
        let (orders, ordered) = mpsc::unbounded_channel();
        let line = Line::new(place, app.to_string(), ordered, tell);
        runtime.spawn(line.run());
        Ok(Self {
            orders,
            last_id: AtomicU64::new(0),
            runtime: Some(runtime),
        })
    }

    fn next_id(&self) -> u64 {
        self.last_id.fetch_add(1, Ordering::Relaxed) + 1
    }
}

impl Client for RemoteClient {
    fn call_any(&self, wire: Wire, input: Payload) -> Answer<Payload> {
        let (answer, answered) = oneshot::channel();
        let call = Call::new(wire, (wire.encode)(input), answer);
        let _ = self.orders.send(Order::Call(self.next_id(), call));
        Box::pin(async move { answered.await.unwrap_or_else(|_| Err(closed())) })
    }

    fn subscribe_any(
        &self,
        wire: Wire,
        input: Payload,
        event: Box<dyn Fn(Result<Payload, Refusal>) + Send + Sync>,
    ) -> Subscription {
        let id = self.next_id();
        let input = (wire.encode)(input);
        let follower = Follower { wire, input, event };
        let _ = self.orders.send(Order::Follow(id, follower));
        let orders = self.orders.clone();
        Subscription(Some(Box::new(move || {
            let _ = orders.send(Order::Leave(id));
        })))
    }
}

impl Drop for RemoteClient {
    fn drop(&mut self) {
        let _ = self.orders.send(Order::Stop);
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// Nobody can say whether the server did what it was asked.
pub(super) fn lost(host: &str) -> Refusal {
    let message = format!(
        "The connection to {host} was lost before it answered, so this may have been done or not. \
         Check it when the connection is back."
    );
    tagged("ConnectionLost", "connection-lost", message)
}

pub(super) fn not_sent(host: &str) -> Refusal {
    let message = format!("There is no connection to {host}, so this wasn't done.");
    tagged("ConnectionLost", "not-connected", message)
}

fn closed() -> Refusal {
    tagged("Unavailable", "closing", "The window is closing.".into())
}

fn tagged(tag: &str, reason: &str, message: String) -> Refusal {
    Refusal {
        details: json!({ "_tag": tag }),
        ..Refusal::new(reason, message)
    }
}

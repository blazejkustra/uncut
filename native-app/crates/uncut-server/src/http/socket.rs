//! One client's connection. Everything it is sent goes through one task, so an answer comes after
//! the events that happened before it, and a client that doesn't read holds up only itself.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use axum::http::Uri;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;
use tokio::time::timeout;
use uncut_protocol::{
    ClientFrame, FIRST_CREDIT, Hello, PROTOCOL, Refusal, Request, Response, Welcome,
};
use url::form_urlencoded;

use crate::methods::{self, Kind, Method};
use crate::refusals;
use crate::service::{Core, Events};

pub(super) const LONGEST_FRAME: usize = 16 * 1024 * 1024;
const LONGEST_NOTE: usize = 64;
const TIME_FOR_HELLO: Duration = Duration::from_secs(10);
/// Past these, the client waits or is refused.
const MOST_CALLS: usize = 64;
const MOST_STREAMS: usize = 64;

struct Connection {
    core: Arc<Core>,
    socket: WebSocket,
    streams: BTreeMap<u64, Stream>,
    calls: JoinSet<(u64, Result<Value, Refusal>)>,
    wake: Arc<Notify>,
    /// Until the server stops listening.
    is_open: watch::Receiver<()>,
}

struct Stream {
    events: Box<dyn Events>,
    write: fn(uncut_protocol::Payload) -> Value,
    credit: u32,
}

/// Why a connection ends.
enum End {
    /// The client left or can't be reached.
    Gone,
    /// The client doesn't keep to the protocol.
    Broken(&'static str),
}

/// What a window that comes back says about how it lost its last connection.
pub(super) fn last_drop(uri: &Uri) -> Option<String> {
    let mut fields = form_urlencoded::parse(uri.query()?.as_bytes());
    let (_, why) = fields.find(|(name, _)| name == "dropped")?;
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_.,=-".contains(&byte);
    let is_note = (1..=LONGEST_NOTE).contains(&why.len()) && why.bytes().all(is_plain);
    is_note.then(|| why.into_owned())
}

pub(super) async fn talk(core: Arc<Core>, socket: WebSocket, is_open: watch::Receiver<()>) {
    let since = Instant::now();
    let mut connection = Connection {
        core,
        socket,
        streams: BTreeMap::new(),
        calls: JoinSet::new(),
        wake: Arc::default(),
        is_open,
    };
    if let End::Broken(reason) = connection.run().await {
        let frame = CloseFrame {
            code: close_code::POLICY,
            reason: reason.into(),
        };
        let _ = connection.socket.send(Message::Close(Some(frame))).await;
    }
    let seconds = since.elapsed().as_secs();
    tracing::info!("a window's connection closed after {seconds} s");
}

impl Connection {
    async fn run(&mut self) -> End {
        if let Err(end) = self.greet().await {
            return end;
        }
        loop {
            if let Err(end) = self.step().await {
                return end;
            }
        }
    }

    async fn greet(&mut self) -> Result<(), End> {
        let hello = timeout(TIME_FOR_HELLO, self.socket.recv()).await;
        let Ok(Some(Ok(Message::Text(hello)))) = hello else {
            return Err(End::Broken("expected hello"));
        };
        let hello: Hello =
            serde_json::from_str(&hello).map_err(|_| End::Broken("expected hello"))?;
        let app = self.core.version.clone();
        let error = (hello.protocol != PROTOCOL).then(|| other_protocol(&app, &hello).to_wire());
        let is_refused = error.is_some();
        let welcome = Welcome {
            protocol: PROTOCOL,
            app,
            methods: methods::names(),
            error,
        };
        self.send(&welcome).await?;
        if is_refused {
            return Err(End::Broken("another protocol"));
        }
        Ok(())
    }

    async fn step(&mut self) -> Result<(), End> {
        tokio::select! {
            _ = self.is_open.changed() => Err(End::Gone),
            Some(answer) = self.calls.join_next() => {
                let (id, result) = answer.map_err(|_| End::Broken("a call failed"))?;
                self.send_events().await?;
                self.answer(id, result).await
            }
            () = self.wake.notified() => self.send_events().await,
            message = self.socket.recv(), if self.calls.len() < MOST_CALLS => {
                match message {
                    Some(Ok(Message::Text(text))) => self.read(&text).await,
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => Ok(()),
                    Some(Ok(Message::Binary(_))) => Err(End::Broken("frames are text")),
                    Some(Ok(Message::Close(_)) | Err(_)) | None => Err(End::Gone),
                }
            }
        }
    }

    async fn read(&mut self, text: &str) -> Result<(), End> {
        let frame = serde_json::from_str(text).map_err(|_| End::Broken("not a frame"))?;
        match frame {
            ClientFrame::Request(request) => self.begin(request).await,
            ClientFrame::Credit { id, credit } => {
                if let Some(stream) = self.streams.get_mut(&id) {
                    stream.credit = stream.credit.saturating_add(credit);
                }
                self.send_events().await
            }
            ClientFrame::Cancel { id, .. } => match self.streams.remove(&id) {
                Some(_) => {
                    let end = Value::Null;
                    self.send(&Response::End { id, end }).await
                }
                None => Ok(()),
            },
        }
    }

    async fn begin(&mut self, request: Request) -> Result<(), End> {
        let Request {
            id,
            method: name,
            payload,
        } = request;
        if self.streams.contains_key(&id) {
            return Err(End::Broken("a stream has this id"));
        }
        let Some(method) = methods::find(&name) else {
            return self
                .answer(id, Err(Refusal::not_available(&short(&name))))
                .await;
        };
        let payload = match payload {
            Value::Null => Value::Object(serde_json::Map::new()),
            payload => payload,
        };
        let input = match (method.read)(&name, payload) {
            Ok(input) => input,
            Err(refusal) => return self.answer(id, Err(refusal)).await,
        };
        match method.kind {
            Kind::Call(call) => {
                let answer = call(&self.core, input);
                let write = method.write;
                self.calls
                    .spawn(async move { (id, answer.await.map(write)) });
                Ok(())
            }
            Kind::Feed(_) if self.streams.len() == MOST_STREAMS => {
                self.answer(id, Err(refusals::busy())).await
            }
            Kind::Feed(listen) => {
                let events = listen(&self.core, Arc::clone(&self.wake));
                let stream = Stream::new(events, method);
                self.streams.insert(id, stream);
                self.send_events().await
            }
        }
    }

    /// Sends what waits in the streams, in the order it happened.
    async fn send_events(&mut self) -> Result<(), End> {
        while let Some((id, event)) = self.next_event() {
            if self.is_open.has_changed().is_err() {
                return Err(End::Gone);
            }
            self.send(&Response::Event { id, event }).await?;
        }
        Ok(())
    }

    fn next_event(&mut self) -> Option<(u64, Value)> {
        let ready = self.streams.iter_mut().filter(|(_, it)| it.credit > 0);
        let ready = ready.filter_map(|(id, stream)| Some((stream.events.oldest()?, *id, stream)));
        let (_, id, stream) = ready.min_by_key(|(number, ..)| *number)?;
        let event = (stream.write)(stream.events.take()?);
        stream.credit -= 1;
        Some((id, event))
    }

    async fn answer(&mut self, id: u64, result: Result<Value, Refusal>) -> Result<(), End> {
        let response = match result {
            Ok(ok) => Response::Ok { id, ok },
            Err(refusal) => {
                let error = refusal.to_wire();
                Response::Error { id, error }
            }
        };
        self.send(&response).await
    }

    async fn send(&mut self, frame: &impl Serialize) -> Result<(), End> {
        let text = serde_json::to_string(frame).map_err(|_| End::Gone)?;
        let sent = self.socket.send(Message::Text(text.into())).await;
        sent.map_err(|_| End::Gone)
    }
}

impl Stream {
    fn new(events: Box<dyn Events>, method: &Method) -> Self {
        Self {
            events,
            write: method.write,
            credit: FIRST_CREDIT,
        }
    }
}

/// Text of the client in a message to it.
fn short(text: &str) -> String {
    text.chars().take(80).collect()
}

fn other_protocol(app: &str, hello: &Hello) -> Refusal {
    let message = format!(
        "This Uncut server ({app}) speaks version {PROTOCOL} of the protocol, and the Uncut that \
         connects ({}) speaks version {}. Update the older one.",
        short(&hello.app),
        hello.protocol
    );
    Refusal {
        details: serde_json::json!({ "_tag": "OtherProtocol" }),
        ..Refusal::new("other-protocol", message)
    }
}

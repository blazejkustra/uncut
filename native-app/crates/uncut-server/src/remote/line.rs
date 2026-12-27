//! The task behind a `RemoteClient`: connects, sends, notices silence and connects again.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::Duration;

use axum::http::StatusCode;
use axum::http::header::{
    CONNECTION, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, UPGRADE,
};
use futures_util::{SinkExt, StreamExt};
use reqwest::Upgraded;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use uncut_protocol::{
    ClientFrame, Hello, PROTOCOL, Payload, Refusal, Request, Response, Welcome, Wire,
};

use super::connection::{Status, lost, not_sent};
use super::{Place, problems};

/// For everything until the server has said welcome.
const TIME_TO_CONNECT: Duration = Duration::from_secs(8);
/// A call that nobody could send for this long is refused.
const PATIENCE: Duration = Duration::from_secs(15);
const PING_EVERY: Duration = Duration::from_secs(2);
const LONGEST_SILENCE: Duration = Duration::from_secs(6);
const FIRST_REST: Duration = Duration::from_millis(250);
const LONGEST_REST: Duration = Duration::from_secs(5);
const LONGEST_MESSAGE: usize = 256 * 1024 * 1024;

type Socket = WebSocketStream<Upgraded>;
type Answer = oneshot::Sender<Result<Payload, Refusal>>;

pub(super) enum Order {
    Call(u64, Call),
    Follow(u64, Follower),
    Leave(u64),
    Stop,
}

pub(super) struct Call {
    wire: Wire,
    input: Value,
    answer: Answer,
    since: Instant,
}

impl Call {
    pub fn new(wire: Wire, input: Value, answer: Answer) -> Self {
        Self {
            wire,
            input,
            answer,
            since: Instant::now(),
        }
    }
}

pub(super) struct Follower {
    pub wire: Wire,
    pub input: Value,
    pub event: Box<dyn Fn(Result<Payload, Refusal>) + Send + Sync>,
}

/// Why a connection ended. The code goes into the log of the server.
struct Dropped {
    why: String,
    code: &'static str,
}

/// The client was dropped.
struct Stopped;

pub(super) struct Line {
    place: Place,
    app: String,
    orders: mpsc::UnboundedReceiver<Order>,
    tell: Box<dyn Fn(Status) + Send + Sync>,
    followers: BTreeMap<u64, Follower>,
    waiting: VecDeque<(u64, Call)>,
    sent: HashMap<u64, Call>,
    /// The project that is on the screen. A server that was started again hasn't opened it.
    project: Option<String>,
    last_drop: Option<&'static str>,
}

impl Line {
    pub fn new(
        place: Place,
        app: String,
        orders: mpsc::UnboundedReceiver<Order>,
        tell: Box<dyn Fn(Status) + Send + Sync>,
    ) -> Self {
        Self {
            place,
            app,
            orders,
            tell,
            followers: BTreeMap::new(),
            waiting: VecDeque::new(),
            sent: HashMap::new(),
            project: None,
            last_drop: None,
        }
    }

    pub async fn run(mut self) {
        (self.tell)(Status::Connecting);
        let mut rest = FIRST_REST;
        loop {
            let connecting = connect(self.place.clone(), self.app.clone(), self.last_drop);
            let Ok(connected) = self.meanwhile(connecting).await else {
                return;
            };
            let why = match connected {
                Ok(socket) => {
                    rest = FIRST_REST;
                    match self.talk(socket).await {
                        Ok(dropped) => {
                            self.last_drop = Some(dropped.code);
                            dropped.why
                        }
                        Err(Stopped) => return,
                    }
                }
                Err(why) => why,
            };
            self.lose();
            (self.tell)(Status::Lost { why });
            if self.meanwhile(sleep(rest)).await.is_err() {
                return;
            }
            rest = (rest * 2).min(LONGEST_REST);
        }
    }

    /// Takes orders while there is no connection.
    async fn meanwhile<T>(&mut self, work: impl Future<Output = T>) -> Result<T, Stopped> {
        let mut work = std::pin::pin!(work);
        let mut tick = interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                done = &mut work => return Ok(done),
                order = self.orders.recv() => match order {
                    None | Some(Order::Stop) => return Err(Stopped),
                    Some(Order::Call(id, call)) => self.waiting.push_back((id, call)),
                    Some(Order::Follow(id, follower)) => {
                        self.followers.insert(id, follower);
                    }
                    Some(Order::Leave(id)) => {
                        self.followers.remove(&id);
                    }
                },
                _ = tick.tick() => self.refuse_old(),
            }
        }
    }

    fn refuse_old(&mut self) {
        while let Some((_, call)) = self
            .waiting
            .pop_front_if(|(_, call)| call.since.elapsed() > PATIENCE)
        {
            let _ = call.answer.send(Err(not_sent(&self.place.address.host())));
        }
    }

    /// Nobody knows what became of the calls that were sent.
    fn lose(&mut self) {
        for (_, call) in self.sent.drain() {
            let _ = call.answer.send(Err(lost(&self.place.address.host())));
        }
    }

    async fn talk(&mut self, mut socket: Socket) -> Result<Dropped, Stopped> {
        if let Err(dropped) = self.begin(&mut socket).await {
            return Ok(dropped);
        }
        (self.tell)(Status::Connected);
        let mut tick = interval(PING_EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last_tick = Instant::now();
        let mut last_heard = Instant::now();
        loop {
            let done = tokio::select! {
                order = self.orders.recv() => match order {
                    None | Some(Order::Stop) => {
                        let _ = socket.close(None).await;
                        return Err(Stopped);
                    }
                    Some(order) => self.carry_out(order, &mut socket).await,
                },
                message = socket.next() => {
                    last_heard = Instant::now();
                    match message {
                        Some(Ok(message)) => self.read(message, &mut socket).await,
                        Some(Err(_)) | None => Err(self.closed("closed")),
                    }
                }
                _ = tick.tick() => {
                    // This computer slept, so the silence says nothing about the server.
                    if last_tick.elapsed() > PING_EVERY * 2 {
                        last_heard = Instant::now();
                    }
                    last_tick = Instant::now();
                    if last_heard.elapsed() > LONGEST_SILENCE {
                        Err(self.closed("silence"))
                    } else {
                        let ping = socket.send(Message::Ping(Vec::new().into())).await;
                        ping.map_err(|_| self.closed("ping"))
                    }
                }
            };
            if let Err(dropped) = done {
                return Ok(dropped);
            }
        }
    }

    fn closed(&self, code: &'static str) -> Dropped {
        let host = self.place.address.host();
        let why = match code {
            "silence" => problems::no_answer(&host),
            _ => format!("The connection to {host} was closed."),
        };
        Dropped { why, code }
    }

    /// Everything that waited for a connection, after the project is as it was on the screen.
    async fn begin(&mut self, socket: &mut Socket) -> Result<(), Dropped> {
        if let Some(folder) = self.project.clone() {
            self.reopen(&folder, socket).await?;
        }
        for (id, follower) in &self.followers {
            let request = request(*id, follower.wire, follower.input.clone());
            send(socket, &request)
                .await
                .map_err(|_| self.closed("send"))?;
        }
        while let Some((id, call)) = self.waiting.pop_front() {
            self.send_call(id, call, socket).await?;
        }
        Ok(())
    }

    async fn reopen(&mut self, folder: &str, socket: &mut Socket) -> Result<(), Dropped> {
        let now = self.ask("project.get", json!({}), socket).await?;
        let is_closed = now.is_err_and(|error| error["reason"] == "no-project");
        if is_closed {
            let opened = self.ask("project.open", json!({ "dir": folder }), socket);
            if let Err(error) = opened.await? {
                tracing::warn!("the server can't open the project again: {error}");
            }
        }
        Ok(())
    }

    /// A question before anything else is on its way.
    async fn ask(
        &self,
        method: &str,
        payload: Value,
        socket: &mut Socket,
    ) -> Result<Result<Value, Value>, Dropped> {
        let asked = Request {
            id: 0,
            method: method.to_string(),
            payload,
        };
        let answer = async {
            send(socket, &ClientFrame::Request(asked)).await?;
            loop {
                match receive(socket).await? {
                    Response::Ok { ok, .. } => return Ok(Ok(ok)),
                    Response::Error { error, .. } => return Ok(Err(error)),
                    Response::Event { .. } | Response::End { .. } => {}
                }
            }
        };
        let answered = timeout(PATIENCE, answer).await;
        answered
            .unwrap_or(Err(()))
            .map_err(|()| self.closed("reopening"))
    }

    async fn carry_out(&mut self, order: Order, socket: &mut Socket) -> Result<(), Dropped> {
        match order {
            Order::Call(id, call) => self.send_call(id, call, socket).await,
            Order::Follow(id, follower) => {
                let request = request(id, follower.wire, follower.input.clone());
                self.followers.insert(id, follower);
                let sent = send(socket, &request).await;
                sent.map_err(|()| self.closed("send"))
            }
            Order::Leave(id) => {
                self.followers.remove(&id);
                let sent = send(socket, &ClientFrame::Cancel { id, cancel: true }).await;
                sent.map_err(|()| self.closed("send"))
            }
            Order::Stop => Ok(()),
        }
    }

    async fn send_call(&mut self, id: u64, call: Call, socket: &mut Socket) -> Result<(), Dropped> {
        let request = request(id, call.wire, call.input.clone());
        self.sent.insert(id, call);
        let sent = send(socket, &request).await;
        sent.map_err(|()| self.closed("send"))
    }

    async fn read(&mut self, message: Message, socket: &mut Socket) -> Result<(), Dropped> {
        let text = match message {
            Message::Text(text) => text,
            Message::Close(_) => return Err(self.closed("closed")),
            _ => return Ok(()),
        };
        let frame = serde_json::from_str(&text).map_err(|_| self.closed("frame"))?;
        match frame {
            Response::Ok { id, ok } => self.answer(id, |wire| decoded(wire, ok)),
            Response::Error { id, error } => {
                if let Some(follower) = self.followers.get(&id) {
                    (follower.event)(Err(refusal_of(error)));
                } else {
                    self.answer(id, |_| Err(refusal_of(error)));
                }
            }
            Response::Event { id, event } => {
                self.take_event(id, event);
                let sent = send(socket, &ClientFrame::Credit { id, credit: 1 }).await;
                return sent.map_err(|()| self.closed("send"));
            }
            Response::End { .. } => {}
        }
        Ok(())
    }

    fn answer(&mut self, id: u64, result: impl FnOnce(Wire) -> Result<Payload, Refusal>) {
        if let Some(call) = self.sent.remove(&id) {
            let _ = call.answer.send(result(call.wire));
        }
    }

    fn take_event(&mut self, id: u64, event: Value) {
        let Some(follower) = self.followers.get(&id) else {
            return;
        };
        if follower.wire.name == "project.subscribe" {
            self.project = event["dir"].as_str().map(str::to_string);
        }
        (follower.event)(decoded(follower.wire, event));
    }
}

/// A server of another version refuses questions that this one knows.
fn refusal_of(error: Value) -> Refusal {
    let refusal = Refusal::from_wire(error);
    match refusal.reason.as_str() {
        "invalid-request" | "unknown-method" => {
            tracing::warn!("the server said: {}", refusal.message);
            Refusal::new("internal", problems::OTHER_VERSION)
        }
        _ => refusal,
    }
}

fn decoded(wire: Wire, value: Value) -> Result<Payload, Refusal> {
    (wire.decode)(value).map_err(|error| {
        tracing::warn!(
            "the server answered {} with something else: {error}",
            wire.name
        );
        Refusal::new("internal", problems::OTHER_VERSION)
    })
}

fn request(id: u64, wire: Wire, payload: Value) -> ClientFrame {
    ClientFrame::Request(Request {
        id,
        method: wire.name.to_string(),
        payload,
    })
}

async fn send(socket: &mut Socket, frame: &impl Serialize) -> Result<(), ()> {
    let text = serde_json::to_string(frame).map_err(drop)?;
    socket.send(Message::text(text)).await.map_err(drop)
}

async fn receive<T: serde::de::DeserializeOwned>(socket: &mut Socket) -> Result<T, ()> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => return serde_json::from_str(&text).map_err(drop),
            Some(Ok(Message::Close(_)) | Err(_)) | None => return Err(()),
            Some(Ok(_)) => {}
        }
    }
}

async fn connect(
    place: Place,
    app: String,
    last_drop: Option<&'static str>,
) -> Result<Socket, String> {
    let host = place.address.host();
    let connected = timeout(TIME_TO_CONNECT, async {
        place.address.check().await?;
        let mut socket = open(&place, last_drop).await?;
        greet(&mut socket, app).await?;
        Ok(socket)
    });
    let connected = connected.await;
    connected.unwrap_or_else(|_| Err(problems::no_answer(&host)))
}

/// Through the HTTP client, so that certificates are checked as for the footage.
async fn open(place: &Place, last_drop: Option<&'static str>) -> Result<Socket, String> {
    let mut address = place.address.at("/ws");
    if let Some(code) = last_drop {
        address = format!("{address}?dropped={code}");
    }
    let key = generate_key();
    let asked = Place::http()?
        .get(address)
        .bearer_auth(&place.token.0)
        .header(CONNECTION, "Upgrade")
        .header(UPGRADE, "websocket")
        .header(SEC_WEBSOCKET_VERSION, "13")
        .header(SEC_WEBSOCKET_KEY, &key);
    let answer = asked.send().await;
    let answer = answer.map_err(|error| problems::of_request(place, &error))?;
    if answer.status() != StatusCode::SWITCHING_PROTOCOLS {
        return Err(match answer.status() {
            StatusCode::OK | StatusCode::NOT_FOUND => problems::NOT_UNCUT.to_string(),
            status => problems::of_status(status),
        });
    }
    let accepted = answer.headers().get(SEC_WEBSOCKET_ACCEPT);
    if accepted.is_none_or(|accepted| accepted != &derive_accept_key(key.as_bytes())) {
        return Err(problems::NOT_UNCUT.to_string());
    }
    let upgraded = answer.upgrade().await;
    let upgraded = upgraded.map_err(|error| problems::of_request(place, &error))?;
    let limits = WebSocketConfig::default()
        .max_message_size(Some(LONGEST_MESSAGE))
        .max_frame_size(Some(LONGEST_MESSAGE));
    Ok(WebSocketStream::from_raw_socket(upgraded, Role::Client, Some(limits)).await)
}

async fn greet(socket: &mut Socket, app: String) -> Result<(), String> {
    let hello = Hello {
        protocol: PROTOCOL,
        app,
    };
    let not_uncut = |()| problems::NOT_UNCUT.to_string();
    send(socket, &hello).await.map_err(not_uncut)?;
    let welcome: Welcome = receive(socket).await.map_err(not_uncut)?;
    match welcome.error {
        Some(error) => Err(Refusal::from_wire(error).message),
        None => Ok(()),
    }
}

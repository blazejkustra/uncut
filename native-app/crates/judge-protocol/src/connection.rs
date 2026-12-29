use std::collections::VecDeque;
use std::net::TcpStream;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Message, WebSocket, client};

use crate::server::TOKEN;

const PATIENCE: Duration = Duration::from_secs(30);
const QUIET: Duration = Duration::from_millis(500);

/// Something the server said, with its place among everything it said on this connection.
pub struct Frame {
    pub place: usize,
    pub id: u64,
    pub kind: Kind,
    pub value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Reply,
    Error,
    Event,
    End,
}

pub struct Connection {
    socket: WebSocket<TcpStream>,
    waiting: VecDeque<Frame>,
    count: usize,
}

impl Connection {
    pub fn to(port: u16) -> Result<Self> {
        let stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(PATIENCE))?;
        let request = format!("ws://127.0.0.1:{port}/ws?token={TOKEN}").into_client_request()?;
        let (socket, _) = client(request, stream).context("connecting")?;
        let mut connection = Self {
            socket,
            waiting: VecDeque::new(),
            count: 0,
        };
        connection.send(&json!({ "protocol": 1, "app": "judge" }))?;
        let welcome = connection.receive()?;
        ensure!(welcome["protocol"] == 1, "unexpected welcome {welcome}");
        Ok(connection)
    }

    pub fn request(&mut self, id: u64, method: &str, payload: &Value) -> Result<()> {
        self.send(&json!({ "id": id, "method": method, "payload": payload }))
    }

    /// The next thing the server says to this request.
    pub fn next_for(&mut self, id: u64) -> Result<Frame> {
        let kept = self.waiting.iter().position(|frame| frame.id == id);
        if let Some(frame) = kept.and_then(|at| self.waiting.remove(at)) {
            return Ok(frame);
        }
        loop {
            let frame = self.next_frame().context("nothing more came")?;
            if frame.id == id {
                return Ok(frame);
            }
            self.waiting.push_back(frame);
        }
    }

    /// Makes this the next thing again.
    pub fn put_back(&mut self, frame: Frame) {
        self.waiting.push_front(frame);
    }

    /// What was said and not asked for, after a moment for more to come.
    pub fn leftovers(&mut self) -> Result<Vec<Frame>> {
        self.socket.get_ref().set_read_timeout(Some(QUIET))?;
        while let Ok(frame) = self.next_frame() {
            self.waiting.push_back(frame);
        }
        Ok(self.waiting.drain(..).collect())
    }

    fn next_frame(&mut self) -> Result<Frame> {
        let mut frame = self.receive()?;
        let id = frame["id"].as_u64().context("a frame without an id")?;
        let (kind, value) = said_in(&mut frame)?;
        if kind == Kind::Event {
            self.send(&json!({ "id": id, "credit": 1 }))?;
        }
        self.count += 1;
        Ok(Frame {
            place: self.count,
            id,
            kind,
            value,
        })
    }

    fn send(&mut self, frame: &Value) -> Result<()> {
        Ok(self.socket.send(Message::text(frame.to_string()))?)
    }

    fn receive(&mut self) -> Result<Value> {
        loop {
            match self.socket.read()? {
                Message::Text(text) => return Ok(serde_json::from_str(&text)?),
                Message::Close(_) => bail!("the server closed the connection"),
                _ => {}
            }
        }
    }
}

fn said_in(frame: &mut Value) -> Result<(Kind, Value)> {
    let kinds = [
        ("ok", Kind::Reply),
        ("error", Kind::Error),
        ("event", Kind::Event),
        ("end", Kind::End),
    ];
    for (key, kind) in kinds {
        if let Some(value) = frame.get_mut(key) {
            return Ok((kind, value.take()));
        }
    }
    bail!("a frame that says nothing: {frame}")
}

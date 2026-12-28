//! A service over the network and a client that speaks frames, as another program would.
#![allow(dead_code)]

pub mod alone;
pub mod projects;
pub mod sounds;
pub mod talk;
pub mod web;

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message, WebSocket, client};
use uncut_server::{
    Access, KeyPlace, Listening, Options, Service, SoundPlaces, Variables, modules,
};

pub const TOKEN: &str = "a-token-for-the-tests-0123456789";
/// A port of this computer that nothing listens at.
const NOWHERE: &str = "http://127.0.0.1:9";
const PATIENCE: Duration = Duration::from_secs(60);

pub struct Server {
    pub folder: TempDir,
    pub listening: Listening,
    pub service: Service,
}

impl Server {
    pub fn start() -> Self {
        Self::start_with(|_, options| options)
    }

    /// `change` gets the folder of the server too.
    pub fn start_with(change: impl FnOnce(&Path, Options) -> Options) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let options = change(folder.path(), options(folder.path()));
        let service = Service::start(options).unwrap();
        let listening = service.listen(access()).unwrap();
        Self {
            folder,
            listening,
            service,
        }
    }

    /// Where projects of the test go, without links in the path.
    pub fn work(&self) -> PathBuf {
        self.folder.path().canonicalize().unwrap()
    }

    pub fn connect(&self) -> Connection {
        Connection::to(self.listening.address(), TOKEN)
    }

    /// A project "Film" that this client has open.
    pub fn film(&self, client: &mut Connection) -> PathBuf {
        let parent = self.work().display().to_string();
        client.ok(
            "project.create",
            json!({ "parentDir": parent, "name": "Film" }),
        );
        self.work().join("Film.uncut")
    }
}

pub fn access() -> Access {
    Access {
        host: "127.0.0.1".to_string(),
        port: 0,
        token: TOKEN.to_string(),
        allowed_origins: Vec::new(),
    }
}

pub fn service(folder: &Path) -> Service {
    Service::start(options(folder)).unwrap()
}

pub fn options(folder: &Path) -> Options {
    let options = Options::new(folder.join("data"), Arc::new(modules(None).unwrap()));
    Options {
        export_worker: env!("CARGO_BIN_EXE_uncut-server").into(),
        agent_bridge: env!("CARGO_BIN_EXE_uncut-server").into(),
        agent_variables: agent_variables(folder),
        key_place: KeyPlace::Memory,
        sound_places: SoundPlaces {
            music: None,
            openverse: NOWHERE.into(),
            freesound: NOWHERE.into(),
            ..SoundPlaces::default()
        },
        ..options
    }
}

/// Nothing of the person at this computer: no login shell, no settings of Claude Code.
fn agent_variables(folder: &Path) -> Variables {
    let variables = [
        ("PATH", std::env::var_os("PATH").unwrap_or_default()),
        ("HOME", folder.join("home").into()),
        ("TMPDIR", std::env::temp_dir().into()),
        ("UNCUT_SHELL_ENV", "off".into()),
    ];
    variables.into_iter().collect()
}

pub struct Connection {
    socket: WebSocket<TcpStream>,
    last_id: u64,
    waiting: VecDeque<Value>,
    /// Grants a stream another event for each one that comes.
    pub grants_credit: bool,
}

impl Connection {
    pub fn to(address: SocketAddr, token: &str) -> Self {
        let mut connection = Self::before_hello(address, token);
        connection.send(&json!({ "protocol": 1, "app": "test" }));
        let welcome = connection.receive();
        assert_eq!(welcome["protocol"], 1, "{welcome}");
        assert_eq!(welcome.get("error"), None);
        connection
    }

    pub fn before_hello(address: SocketAddr, token: &str) -> Self {
        let stream = TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let request = format!("ws://{address}/ws?token={token}");
        let request = request.into_client_request().unwrap();
        let (socket, _) = client(request, stream).unwrap();
        Self {
            socket,
            last_id: 0,
            waiting: VecDeque::new(),
            grants_credit: true,
        }
    }

    pub fn send(&mut self, frame: &Value) {
        self.send_text(&frame.to_string());
    }

    pub fn send_text(&mut self, text: &str) {
        let _ = self.socket.send(Message::text(text));
    }

    /// The next frame from the server, in the order they came.
    pub fn receive(&mut self) -> Value {
        let frame = self.try_receive().expect("the connection is open");
        if self.grants_credit && frame.get("event").is_some() {
            self.send(&json!({ "id": frame["id"], "credit": 1 }));
        }
        frame
    }

    /// Nothing once the server has closed the connection.
    pub fn try_receive(&mut self) -> Option<Value> {
        loop {
            match self.socket.read() {
                Ok(Message::Text(text)) => return serde_json::from_str(&text).ok(),
                Ok(Message::Close(_)) => return None,
                Err(Error::ConnectionClosed | Error::AlreadyClosed | Error::Protocol(_)) => {
                    return None;
                }
                Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::ConnectionReset => {
                    return None;
                }
                Err(error) => panic!("no frame came: {error}"),
                Ok(_) => {}
            }
        }
    }

    pub fn request(&mut self, method: &str, payload: Value) -> u64 {
        self.last_id += 1;
        let id = self.last_id;
        self.send(&json!({ "id": id, "method": method, "payload": payload }));
        id
    }

    /// The answer to a call. Events that come before it are kept for `event`.
    pub fn call(&mut self, method: &str, payload: Value) -> Value {
        let id = self.request(method, payload);
        self.answer(id)
    }

    pub fn answer(&mut self, id: u64) -> Value {
        loop {
            let frame = self.receive();
            if frame["id"] == id && frame.get("event").is_none() {
                return frame;
            }
            self.waiting.push_back(frame);
        }
    }

    pub fn ok(&mut self, method: &str, payload: Value) -> Value {
        let mut answer = self.call(method, payload);
        assert!(answer.get("ok").is_some(), "{method}: {answer}");
        answer["ok"].take()
    }

    pub fn error(&mut self, method: &str, payload: Value) -> Value {
        let mut answer = self.call(method, payload);
        assert!(answer.get("error").is_some(), "{method}: {answer}");
        answer["error"].take()
    }

    /// The next event of a stream.
    pub fn event(&mut self, stream: u64) -> Value {
        let kept = self.waiting.iter().position(|frame| frame["id"] == stream);
        if let Some(mut frame) = kept.and_then(|at| self.waiting.remove(at)) {
            return frame["event"].take();
        }
        loop {
            let mut frame = self.receive();
            if frame["id"] == stream {
                assert!(frame.get("event").is_some(), "{frame}");
                return frame["event"].take();
            }
            self.waiting.push_back(frame);
        }
    }

    /// The next event of a stream that is as wanted.
    pub fn event_where(&mut self, stream: u64, is_wanted: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let event = self.event(stream);
            if is_wanted(&event) {
                return event;
            }
            assert!(start.elapsed() < PATIENCE, "no such event came");
        }
    }

    /// How many events of a stream have come and weren't asked for.
    pub fn event_count(&self, stream: u64) -> usize {
        let waiting = self.waiting.iter();
        waiting.filter(|frame| frame["id"] == stream).count()
    }

    pub fn wait_for_close(&mut self) {
        while self.try_receive().is_some() {}
    }
}

pub fn insert_title(id: &str, start: u32) -> Value {
    json!({ "op": "insert_item", "track": "text", "item": {
        "id": id, "type": "text", "start": start, "duration": 30, "text": id,
        "style": { "preset": "text.title" },
    } })
}

/// The ids of the titles in a snapshot, in order.
pub fn titles(snapshot: &Value) -> Vec<String> {
    let tracks = snapshot["project"]["tracks"]
        .as_array()
        .into_iter()
        .flatten();
    let items = tracks.flat_map(|track| track["items"].as_array().into_iter().flatten());
    items
        .map(|item| item["id"].as_str().unwrap_or_default().to_string())
        .collect()
}

pub struct Answer {
    pub status: u16,
    pub headers: String,
    pub body: Vec<u8>,
}

/// One request as raw text, so that nothing on the way tidies it up.
pub fn http(address: SocketAddr, target: &str, headers: &[(&str, &str)]) -> Answer {
    send(address, "GET", target, headers, &[])
}

pub fn send(
    address: SocketAddr,
    method: &str,
    target: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Answer {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let headers: String = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    let request =
        format!("{method} {target} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{headers}\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    stream.write_all(body).unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    let end = answer.windows(4).position(|four| four == b"\r\n\r\n");
    let end = end.expect("an answer with headers");
    let headers = String::from_utf8_lossy(&answer[..end]).into_owned();
    let status = headers.split(' ').nth(1).and_then(|code| code.parse().ok());
    Answer {
        status: status.expect("a status"),
        headers: headers.to_ascii_lowercase(),
        body: answer[end + 4..].to_vec(),
    }
}

pub fn authorised(address: SocketAddr, target: &str) -> Answer {
    http(
        address,
        target,
        &[("Authorization", &format!("Bearer {TOKEN}"))],
    )
}

pub fn read_project(folder: &Path) -> Value {
    let text = fs::read_to_string(folder.join("project.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

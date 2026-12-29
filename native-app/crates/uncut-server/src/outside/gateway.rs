//! MCP's Streamable HTTP on this computer alone. A request brings the token. One for another host
//! name, or from a web page, is refused first, so that no page reaches it with a name of its own.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::header::{ALLOW, AUTHORIZATION, CONTENT_TYPE, HOST, ORIGIN, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::calls::Calls;
use super::route::folder_asked_for;
use crate::http::{are_equal, bearer_token};

pub const ROUTE: &str = "/mcp";
const LONGEST_BODY: usize = 32 * 1024 * 1024;
const SESSION: &str = "mcp-session-id";
const MOST_SESSIONS: usize = 64;

/// The answer to a message. None for one that wants none. Dropping it ends the work.
pub type Answering = Pin<Box<dyn Future<Output = Option<Value>> + Send>>;
pub type Forward = Arc<dyn Fn(Value) -> Answering + Send + Sync>;

/// Listens until it is dropped.
#[derive(Debug)]
pub struct Gateway {
    port: u16,
    serving: JoinHandle<()>,
}

struct Door {
    port: u16,
    token: String,
    forward: Forward,
    sessions: Mutex<Vec<Session>>,
}

/// A client that talks to the app itself, without an `uncut mcp` between them.
struct Session {
    /// It is told at `initialize`. Clients that don't send it back share the empty one.
    id: String,
    calls: Arc<Calls>,
}

impl Gateway {
    /// Fails when another program has the port.
    pub async fn open(port: u16, token: String, forward: Forward) -> io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
        let port = listener.local_addr()?.port();
        let door = Arc::new(Door {
            port,
            token,
            forward,
            sessions: Mutex::default(),
        });
        let routes = Router::new().fallback(serve).with_state(door);
        let serving = Handle::current().spawn(async move {
            if let Err(error) = axum::serve(listener, routes).await {
                tracing::error!("outside agents can't connect any more: {error}");
            }
        });
        Ok(Self { port, serving })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

async fn serve(State(door): State<Arc<Door>>, request: Request) -> Response {
    let session = request.headers().get(SESSION);
    let session = session.and_then(|session| session.to_str().ok());
    let session = session.unwrap_or_default().to_string();
    if let Err(refused) = door.check(request.headers(), request.method(), request.uri()) {
        return refused.into_response();
    }
    let Ok(body) = to_bytes(request.into_body(), LONGEST_BODY).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, "The message is too long").into_response();
    };
    let message = serde_json::from_slice::<Value>(&body);
    let Ok(message @ Value::Object(_)) = message else {
        return (StatusCode::BAD_REQUEST, "Send one JSON-RPC message").into_response();
    };
    let new = (message["method"] == "initialize").then(|| Uuid::new_v4().to_string());
    let answering = match folder_asked_for(&message) {
        Some(_) => (door.forward)(message),
        None => door
            .calls_of(new.as_ref().unwrap_or(&session))
            .answer(message),
    };
    let answer = match answering.await {
        Some(answer) => ([(CONTENT_TYPE, "application/json")], answer.to_string()).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    };
    match new {
        Some(session) => ([(SESSION, session)], answer).into_response(),
        None => answer,
    }
}

struct Refused(StatusCode, &'static str);

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let Self(status, why) = self;
        match status {
            StatusCode::UNAUTHORIZED => {
                (status, [(WWW_AUTHENTICATE, "Bearer")], why).into_response()
            }
            StatusCode::METHOD_NOT_ALLOWED => (status, [(ALLOW, "POST")], why).into_response(),
            _ => (status, why).into_response(),
        }
    }
}

impl Door {
    /// A session from before this door was opened goes on. The one that rested longest makes room.
    fn calls_of(&self, session: &str) -> Arc<Calls> {
        let mut sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let known = sessions.iter().position(|known| known.id == session);
        let found = match known {
            Some(place) => sessions.remove(place),
            None => Session {
                id: session.to_string(),
                calls: Calls::new(Arc::clone(&self.forward)),
            },
        };
        if sessions.len() == MOST_SESSIONS {
            sessions.remove(0);
        }
        let calls = Arc::clone(&found.calls);
        sessions.push(found);
        calls
    }

    fn check(&self, headers: &HeaderMap, method: &Method, uri: &Uri) -> Result<(), Refused> {
        let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
        let own = ["127.0.0.1", "localhost"].map(|host| format!("{host}:{}", self.port));
        if !text(HOST).is_some_and(|host| own.iter().any(|own| own == host)) {
            return Err(Refused(StatusCode::FORBIDDEN, "Forbidden host"));
        }
        if headers.contains_key(ORIGIN) {
            return Err(Refused(StatusCode::FORBIDDEN, "Forbidden origin"));
        }
        let given = text(AUTHORIZATION).and_then(bearer_token);
        if !given.is_some_and(|given| are_equal(given.as_bytes(), self.token.as_bytes())) {
            return Err(Refused(StatusCode::UNAUTHORIZED, "Unauthorized"));
        }
        if uri.path() != ROUTE {
            return Err(Refused(StatusCode::NOT_FOUND, "Not found"));
        }
        if method != Method::POST {
            return Err(Refused(
                StatusCode::METHOD_NOT_ALLOWED,
                "Method not allowed",
            ));
        }
        Ok(())
    }
}

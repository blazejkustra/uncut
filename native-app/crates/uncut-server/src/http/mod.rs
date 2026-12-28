//! The service over the network: one WebSocket for the methods, and the files of the open project.

mod copies;
mod files;
mod gate;
mod library;
mod made;
mod socket;
mod transfer;

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, CONTENT_TYPE};
use axum::http::{HeaderMap, Uri};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Router};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

pub(crate) use gate::{are_equal, bearer_token, is_loopback};
pub(crate) use made::{FILE_NAME, STRIP_LAYOUT};

use crate::Service;
use crate::methods::host_name;
use crate::service::Core;
use gate::Gate;

/// Where a server listens and who may come in.
#[derive(Clone, Debug)]
pub struct Access {
    pub host: String,
    /// 0 takes a free one.
    pub port: u16,
    pub token: String,
    /// Origins of web pages that may connect, beyond those of this computer.
    pub allowed_origins: Vec<String>,
}

/// A server that listens until it is dropped.
#[derive(Debug)]
pub struct Listening {
    address: SocketAddr,
    serving: JoinHandle<()>,
    /// The connections end with it, before the project closes: a window that sees the project close
    /// wouldn't ask for it again.
    _open: watch::Sender<()>,
}

impl Listening {
    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

impl Service {
    /// Lets clients in over the network.
    pub fn listen(&self, access: Access) -> io::Result<Listening> {
        let core = Arc::clone(self.core());
        let runtime = core.runtime.clone();
        let host = access.host.clone();
        let listener = runtime.block_on(TcpListener::bind((host, access.port)))?;
        let address = listener.local_addr()?;
        let gate = Gate::new(access.token, &access.host, access.allowed_origins);
        let (open, is_open) = watch::channel(());
        let routes = routes(core, Arc::new(gate)).layer(Extension(is_open));
        let serving = runtime.spawn(async move {
            let routes = routes.into_make_service_with_connect_info::<SocketAddr>();
            if let Err(error) = axum::serve(listener, routes).await {
                tracing::error!("the server stopped: {error}");
            }
        });
        Ok(Listening {
            address,
            serving,
            _open: open,
        })
    }
}

fn routes(core: Arc<Core>, gate: Arc<Gate>) -> Router {
    Router::new()
        .route("/ws", get(connect))
        .route("/api/ping", get(ping))
        .route("/api/upload", post(transfer::upload))
        .route("/api/upload/known", get(transfer::known))
        .route(
            "/api/upload/{id}",
            put(transfer::upload_part)
                .get(transfer::upload_progress)
                .delete(transfer::cancel_upload),
        )
        .route("/api/export/{id}", get(transfer::export))
        .route("/media/made/{*what}", get(made::made))
        .route("/media/file/{*id}", get(media))
        .route("/media/thumb/{*id}", get(poster))
        .route("/media/proxy/{*id}", get(copy))
        .route("/media/sfx/{*file}", get(effect))
        .route("/media/recent-thumb/{*id}", get(recent_picture))
        .route("/media/footage-thumb/{*at}", get(footage_picture))
        .route("/library/preview/{*id}", get(preview))
        .route("/library/folder/{*id}", get(folder_sound))
        .fallback(async || files::not_found())
        .with_state(core)
        .layer(from_fn_with_state(gate, guard))
}

async fn guard(
    State(gate): State<Arc<Gate>>,
    ConnectInfo(address): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let checked = gate.check(
        request.headers(),
        request.uri(),
        address.ip(),
        Instant::now(),
    );
    match checked {
        Ok(()) => next.run(request).await,
        Err(refused) => ([(ACCESS_CONTROL_ALLOW_ORIGIN, "*")], refused).into_response(),
    }
}

async fn connect(
    State(core): State<Arc<Core>>,
    Extension(is_open): Extension<watch::Receiver<()>>,
    uri: Uri,
    upgrade: WebSocketUpgrade,
) -> Response {
    if let Some(why) = socket::last_drop(&uri) {
        tracing::info!("a window reconnected; its last connection ended: {why}");
    }
    upgrade
        .max_message_size(socket::LONGEST_FRAME)
        .max_frame_size(socket::LONGEST_FRAME)
        .on_upgrade(|socket| socket::talk(core, socket, is_open))
}

async fn ping(State(core): State<Arc<Core>>) -> Response {
    let body = json!({ "ok": true, "version": core.version, "hostname": host_name() });
    let headers = [
        (CONTENT_TYPE, "application/json"),
        (ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
    ];
    (headers, body.to_string()).into_response()
}

async fn media(State(core): State<Arc<Core>>, uri: Uri, headers: HeaderMap) -> Response {
    files::media(&core, uri.path(), &headers).await
}

async fn copy(State(core): State<Arc<Core>>, uri: Uri, headers: HeaderMap) -> Response {
    copies::copy(&core, uri.path(), &headers).await
}

async fn poster(State(core): State<Arc<Core>>, uri: Uri) -> Response {
    files::poster(&core, uri.path()).await
}

async fn preview(State(core): State<Arc<Core>>, uri: Uri, headers: HeaderMap) -> Response {
    library::preview(&core, uri.path(), &headers).await
}

async fn folder_sound(State(core): State<Arc<Core>>, uri: Uri, headers: HeaderMap) -> Response {
    library::folder_sound(&core, uri.path(), &headers).await
}

async fn effect(uri: Uri, headers: HeaderMap) -> Response {
    library::effect(uri.path(), &headers)
}

async fn recent_picture(State(core): State<Arc<Core>>, uri: Uri) -> Response {
    library::recent_picture(&core, uri.path()).await
}

async fn footage_picture(State(core): State<Arc<Core>>, uri: Uri) -> Response {
    library::footage_picture(&core, uri.path()).await
}

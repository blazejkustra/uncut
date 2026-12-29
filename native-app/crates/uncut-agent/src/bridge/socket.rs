use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::OwnedReadHalf;
use tokio::net::{UnixListener, UnixStream};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use super::mcp;
use crate::session::folder;
use crate::team::Agents;

const LONGEST_WAIT_FOR_TOKEN: Duration = Duration::from_secs(10);
const LONGEST_TOKEN: u64 = 200;
/// macOS takes no longer paths of sockets.
const LONGEST_PATH: usize = 100;

/// Where the bridges of all agents connect to. Only this user can.
#[derive(Debug)]
pub struct Socket {
    path: PathBuf,
    listener: std::sync::Mutex<Option<UnixListener>>,
    closing: CancellationToken,
    _folder: TempDir,
}

impl Socket {
    pub fn open(runtime: &Handle) -> io::Result<Self> {
        let _runtime = runtime.enter();
        let mut folder = folder::make()?;
        let path_in = |folder: &TempDir| folder.path().join("tools.sock");
        if path_in(&folder).as_os_str().len() > LONGEST_PATH {
            folder = folder::make_in(Path::new("/tmp"))?;
        }
        let path = path_in(&folder);
        Ok(Self {
            listener: std::sync::Mutex::new(Some(UnixListener::bind(&path)?)),
            path,
            closing: CancellationToken::new(),
            _folder: folder,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Takes calls for these agents, once.
    pub fn serve(&self, runtime: &Handle, agents: Agents) {
        let listener = self
            .listener
            .lock()
            .ok()
            .and_then(|mut listener| listener.take());
        let closing = self.closing.clone();
        if let Some(listener) = listener {
            runtime.spawn(async move {
                let taking = take_calls(listener, agents, closing.clone());
                closing.run_until_cancelled(taking).await;
            });
        }
    }

    pub fn close(&self) {
        self.closing.cancel();
    }
}

async fn take_calls(listener: UnixListener, agents: Agents, closing: CancellationToken) {
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(error) => {
                tracing::warn!("a bridge couldn't connect: {error}");
                // Too many open files, for example. It passes.
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        let (agents, closing) = (agents.clone(), closing.clone());
        tokio::spawn(async move {
            closing.run_until_cancelled(serve_one(stream, agents)).await;
        });
    }
}

/// The first line has to be the token of a session. The answer is the group of its programs, which
/// the bridge ends when Uncut is gone.
async fn serve_one(stream: UnixStream, agents: Agents) {
    let (read, mut write) = stream.into_split();
    let mut read = BufReader::new(read);
    let token = tokio::time::timeout(LONGEST_WAIT_FOR_TOKEN, token_of(&mut read)).await;
    let Ok(Some(token)) = token else {
        return;
    };
    let Some(group) = agents.group_of(token.clone()).await else {
        return;
    };
    let hello = format!("{}\n", group.number());
    if write.write_all(hello.as_bytes()).await.is_ok() {
        mcp::serve(read, write, agents, token).await;
    }
}

async fn token_of(read: &mut BufReader<OwnedReadHalf>) -> Option<String> {
    let mut line = String::new();
    read.take(LONGEST_TOKEN).read_line(&mut line).await.ok()?;
    let token = line.strip_suffix('\n')?.trim();
    (!token.is_empty()).then(|| token.to_string())
}

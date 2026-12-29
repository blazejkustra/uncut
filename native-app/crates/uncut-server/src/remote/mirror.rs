//! Files that the server made of a project, kept on this Mac while a window shows it. Each is asked
//! for again with the tag it has, so that a change arrives and nothing is sent twice.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use axum::http::StatusCode;
use percent_encoding::percent_decode_str;
use reqwest::header::{ETAG, HeaderMap, IF_NONE_MATCH};
use reqwest::{Client as Http, Response};
use tempfile::TempDir;
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use tokio::time::Instant;

use super::Place;
use crate::http::{FILE_NAME, STRIP_LAYOUT};

/// Long enough for the strip of a long video, which the server makes when it is asked for.
const LONGEST: Duration = Duration::from_secs(15 * 60);
/// What isn't there yet may be made at any moment.
const MISSING_LASTS: Duration = Duration::from_secs(2);
const MOST_AT_ONCE: usize = 6;
const PLAIN_NAME: &str = "file";

/// Something of the server on this Mac.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Kept {
    pub file: PathBuf,
    /// How the frames of a strip lie.
    pub layout: Option<String>,
    tag: Option<String>,
}

#[derive(Default)]
struct Entry {
    kept: Option<Kept>,
    checked: Option<Instant>,
    is_fetching: bool,
}

impl Entry {
    fn is_new(&self, lasts: Duration) -> bool {
        let lasts = match self.kept {
            Some(_) => lasts,
            None => lasts.min(MISSING_LASTS),
        };
        self.checked
            .is_some_and(|checked| checked.elapsed() <= lasts)
    }
}

pub(super) struct Mirror {
    place: Place,
    http: Http,
    runtime: Handle,
    folder: TempDir,
    entries: Mutex<HashMap<String, Entry>>,
    lanes: Semaphore,
    changed: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Mirror {
    pub fn new(place: Place, runtime: Handle) -> io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            http: Place::http().map_err(io::Error::other)?,
            place,
            runtime,
            folder: tempfile::Builder::new().prefix("uncut-remote-").tempdir()?,
            entries: Mutex::default(),
            lanes: Semaphore::new(MOST_AT_ONCE),
            changed: OnceLock::new(),
        }))
    }

    /// Called from another thread whenever `look` would give something else.
    pub fn when_changed(&self, tell: Box<dyn Fn() + Send + Sync>) {
        let _ = self.changed.set(tell);
    }

    /// What is here, at once. It is asked for when it is older than `lasts`.
    pub fn look(self: &Arc<Self>, path: &str, lasts: Duration) -> Option<Kept> {
        let mut entries = self.entries();
        let entry = entries.entry(path.to_string()).or_default();
        if !entry.is_new(lasts) && !entry.is_fetching {
            entry.is_fetching = true;
            let (mirror, path) = (Arc::clone(self), path.to_string());
            self.runtime.spawn(async move { mirror.fetch(&path).await });
        }
        entry.kept.clone()
    }

    /// Waits for it when it isn't here or is older than `lasts`. Not for a thread of a runtime.
    pub fn wait_for(self: &Arc<Self>, path: &str, lasts: Duration) -> Option<Kept> {
        {
            let entries = self.entries();
            let known = entries.get(path);
            if let Some(entry) = known.filter(|entry| entry.is_new(lasts)) {
                return entry.kept.clone();
            }
        }
        self.runtime.block_on(self.fetch(path));
        self.entries().get(path)?.kept.clone()
    }

    async fn fetch(&self, path: &str) {
        let before = self
            .entries()
            .get(path)
            .and_then(|entry| entry.kept.clone());
        let fetched = self.ask(path, before.clone()).await;
        let mut entries = self.entries();
        let entry = entries.entry(path.to_string()).or_default();
        entry.is_fetching = false;
        entry.checked = Some(Instant::now());
        // Without an answer, what was here stays.
        let Ok(now) = fetched else { return };
        let is_news = now != before;
        entry.kept = now;
        drop(entries);
        if let Some(tell) = self.changed.get().filter(|_| is_news) {
            tell();
        }
    }

    async fn ask(&self, path: &str, known: Option<Kept>) -> Result<Option<Kept>, ()> {
        let _lane = self.lanes.acquire().await.map_err(drop)?;
        let asked = self.http.get(self.place.address.at(path));
        let mut asked = asked.bearer_auth(&self.place.token.0).timeout(LONGEST);
        if let Some(tag) = known.as_ref().and_then(|known| known.tag.as_ref()) {
            asked = asked.header(IF_NONE_MATCH, tag);
        }
        let answer = asked.send().await.map_err(drop)?;
        match answer.status() {
            StatusCode::NOT_MODIFIED => Ok(known),
            StatusCode::OK => self.keep(path, answer).await.map(Some),
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(()),
        }
    }

    async fn keep(&self, path: &str, answer: Response) -> Result<Kept, ()> {
        let header = |name: &str| text_of(answer.headers(), name);
        let (tag, layout) = (header(ETAG.as_str()), header(STRIP_LAYOUT));
        let name = header(FILE_NAME).and_then(|name| plain_name(&name));
        let name = name.unwrap_or_else(|| PLAIN_NAME.to_string());
        let bytes = answer.bytes().await.map_err(drop)?;
        let folder = self.folder.path().join(super::digest(path));
        let write = move || -> io::Result<PathBuf> {
            fs::create_dir_all(&folder)?;
            let mut part = tempfile::NamedTempFile::new_in(&folder)?;
            part.write_all(&bytes)?;
            let file = folder.join(name);
            part.persist(&file)?;
            Ok(file)
        };
        let written = self.runtime.spawn_blocking(write).await.map_err(drop)?;
        let file = written.inspect_err(|error| tracing::warn!("a file of the server: {error}"));
        Ok(Kept {
            file: file.map_err(drop)?,
            layout,
            tag,
        })
    }

    fn entries(&self) -> MutexGuard<'_, HashMap<String, Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn text_of(headers: &HeaderMap, name: &str) -> Option<String> {
    Some(headers.get(name)?.to_str().ok()?.to_string())
}

/// A name that stays in its folder.
fn plain_name(encoded: &str) -> Option<String> {
    let name = percent_decode_str(encoded).decode_utf8().ok()?;
    let is_plain = !name.is_empty() && !name.contains(['/', '\0']) && !name.starts_with('.');
    is_plain.then(|| name.into_owned())
}

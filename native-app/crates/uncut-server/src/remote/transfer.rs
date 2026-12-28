//! Files on their way to a server and back. What broke off goes on where it stopped.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::header::{CONTENT_LENGTH, ETAG, IF_RANGE, RANGE};
use reqwest::{Client as Http, RequestBuilder, Response};
use serde_json::Value;
use tokio::runtime::{Builder, Runtime};
use tokio::time::timeout;
use uncut_compat::trouble;
use uncut_media::Cancel;
use uuid::Uuid;

use super::{Place, problems};
use crate::paths::name_of;
use crate::uploads::digest_of;

const PART: usize = 8 * 1024 * 1024;
/// For one part on a slow line.
const LONGEST_PART: Duration = Duration::from_secs(5 * 60);
const LONGEST_SILENCE: Duration = Duration::from_secs(20);
/// Without a byte for this long, nothing is tried any more.
const PATIENCE: Duration = Duration::from_secs(90);
const REST: Duration = Duration::from_secs(1);
const CANCELLED: &str = "Cancelled.";

/// One file on its way. Each function blocks until it is over.
pub struct Transfer<'a> {
    pub place: &'a Place,
    pub cancel: &'a Cancel,
    /// 0 to 1.
    pub tell: &'a mut dyn FnMut(f64),
}

/// Why something didn't work, and whether it may work a moment later.
enum Failed {
    Broken(String),
    Refused(String),
}

/// What is tried again until nothing came for too long.
struct Tries {
    since: Instant,
    reached: u64,
}

impl Tries {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            reached: 0,
        }
    }

    fn is_over(&mut self, reached: u64) -> bool {
        if reached > self.reached {
            self.reached = reached;
            self.since = Instant::now();
        }
        self.since.elapsed() > PATIENCE
    }
}

fn runtime() -> Result<Runtime, String> {
    let runtime = Builder::new_current_thread().enable_all().build();
    runtime.map_err(|error| trouble::sentence(&error))
}

fn share(done: u64, all: u64) -> f64 {
    if all == 0 {
        1.0
    } else {
        done as f64 / all as f64
    }
}

/// Puts a file of this Mac into the project that is open on the server, and gives its place there.
/// One that the project has already isn't sent again.
pub fn upload_file(transfer: Transfer<'_>, file: &Path) -> Result<String, String> {
    let name = name_of(file);
    let unreadable =
        |error: std::io::Error| format!("{name} can't be read: {}.", trouble::reason(&error));
    let mut source = File::open(file).map_err(unreadable)?;
    let size = source.metadata().map_err(unreadable)?.len();
    let mut upload = Upload {
        http: Place::http()?,
        path: format!("/api/upload/{}", Uuid::new_v4().simple()),
        name: utf8_percent_encode(&name, NON_ALPHANUMERIC).to_string(),
        size,
        transfer,
    };
    let digest = digest_of(&mut source, size).map_err(unreadable)?;
    let line = runtime()?;
    if let Some(known) = line.block_on(upload.known(&digest)) {
        return Ok(known);
    }
    let sent = line.block_on(upload.send(&mut source));
    if sent.is_err() {
        let _ = line.block_on(upload.give_up());
    }
    sent
}

struct Upload<'a> {
    http: Http,
    path: String,
    name: String,
    size: u64,
    transfer: Transfer<'a>,
}

/// How far the server is.
enum Reached {
    Offset(u64),
    Place(String),
}

impl Upload<'_> {
    /// None also when the server doesn't answer that, as an older one.
    async fn known(&self, digest: &str) -> Option<String> {
        let (name, size) = (&self.name, self.size);
        let path = format!("/api/upload/known?name={name}&size={size}&digest={digest}");
        let asked = self.http.get(self.transfer.place.address.at(&path));
        match self.ask(asked.timeout(LONGEST_SILENCE)).await {
            Ok(Reached::Place(path)) => Some(path),
            _ => None,
        }
    }

    async fn send(&mut self, source: &mut File) -> Result<String, String> {
        let mut tries = Tries::new();
        let mut offset = 0;
        loop {
            if self.transfer.cancel.is_cancelled() {
                return Err(CANCELLED.to_string());
            }
            (self.transfer.tell)(share(offset, self.size));
            let why = match self.send_part(source, offset).await {
                Ok(Reached::Place(path)) => return Ok(path),
                Ok(Reached::Offset(reached)) => {
                    offset = reached;
                    tries.is_over(offset);
                    continue;
                }
                Err(Failed::Refused(why)) => return Err(why),
                Err(Failed::Broken(why)) => why,
            };
            if tries.is_over(offset) {
                return Err(why);
            }
            tokio::time::sleep(REST).await;
            match self.reached().await {
                Ok(Reached::Place(path)) => return Ok(path),
                Ok(Reached::Offset(reached)) => offset = reached,
                Err(Failed::Refused(why)) => return Err(why),
                Err(Failed::Broken(_)) => {}
            }
        }
    }

    async fn send_part(&self, source: &mut File, offset: u64) -> Result<Reached, Failed> {
        let mut part = Vec::new();
        let read = source
            .seek(SeekFrom::Start(offset))
            .and_then(|_| source.take(PART as u64).read_to_end(&mut part));
        read.map_err(|error| {
            Failed::Refused(format!(
                "The file can't be read: {}.",
                trouble::reason(&error)
            ))
        })?;
        let (path, name, size) = (&self.path, &self.name, self.size);
        let path = format!("{path}?name={name}&size={size}&offset={offset}");
        let asked = self.http.put(self.transfer.place.address.at(&path));
        self.ask(asked.body(part).timeout(LONGEST_PART)).await
    }

    async fn reached(&self) -> Result<Reached, Failed> {
        let asked = self.http.get(self.transfer.place.address.at(&self.path));
        self.ask(asked.timeout(LONGEST_SILENCE)).await
    }

    async fn ask(&self, asked: RequestBuilder) -> Result<Reached, Failed> {
        let answer = answered(self.transfer.place, asked).await?;
        let status = answer.status();
        let text = answer.text().await;
        let text = text.map_err(|error| broken(self.transfer.place, &error))?;
        if status == StatusCode::CONFLICT && !text.starts_with("Open a project") {
            return Err(Failed::Broken(text));
        }
        if status != StatusCode::OK {
            return Err(Failed::Refused(text));
        }
        let told: Value = serde_json::from_str(&text).unwrap_or_default();
        let place = told["path"]
            .as_str()
            .map(|path| Reached::Place(path.into()));
        let offset = || told["offset"].as_u64().map(Reached::Offset);
        let not_uncut = || Failed::Refused(problems::NOT_UNCUT.to_string());
        place.or_else(offset).ok_or_else(not_uncut)
    }

    async fn give_up(&self) -> Result<(), Failed> {
        let asked = self.http.delete(self.transfer.place.address.at(&self.path));
        answered(self.transfer.place, asked.timeout(LONGEST_SILENCE)).await?;
        Ok(())
    }
}

fn broken(place: &Place, error: &reqwest::Error) -> Failed {
    Failed::Broken(problems::of_request(place, error))
}

async fn answered(place: &Place, asked: RequestBuilder) -> Result<Response, Failed> {
    let answer = asked.bearer_auth(&place.token.0).send().await;
    let answer = answer.map_err(|error| broken(place, &error))?;
    match answer.status() {
        status @ (StatusCode::UNAUTHORIZED | StatusCode::TOO_MANY_REQUESTS) => {
            Err(Failed::Refused(problems::of_status(status)))
        }
        _ => Ok(answer),
    }
}

/// Brings the video of a finished export to a file of this Mac, which appears once it is whole.
pub fn download_export(transfer: Transfer<'_>, job: &str, to: &Path) -> Result<(), String> {
    let name = name_of(to);
    let part = to.with_file_name(format!(".{name}.part-{}", Uuid::new_v4().simple()));
    let mut download = Download {
        http: Place::http()?,
        path: format!("/api/export/{}", utf8_percent_encode(job, NON_ALPHANUMERIC)),
        part: part.clone(),
        tag: None,
        size: 0,
        transfer,
    };
    let saved = runtime()?.block_on(download.fetch());
    let saved = saved.and_then(|()| {
        fs::rename(&part, to)
            .map_err(|error| format!("{name} can't be written: {}.", trouble::reason(&error)))
    });
    if saved.is_err() {
        let _ = fs::remove_file(&part);
    }
    saved
}

struct Download<'a> {
    http: Http,
    path: String,
    part: PathBuf,
    /// Of the version that the part is of.
    tag: Option<String>,
    size: u64,
    transfer: Transfer<'a>,
}

impl Download<'_> {
    async fn fetch(&mut self) -> Result<(), String> {
        let opened = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.part);
        let mut file = opened.map_err(|error| not_written(&error))?;
        let mut tries = Tries::new();
        let mut arrived = 0;
        loop {
            let why = match self.fetch_rest(&mut file, &mut arrived).await {
                Ok(()) => return file.sync_all().map_err(|error| not_written(&error)),
                Err(Failed::Refused(why)) => return Err(why),
                Err(Failed::Broken(why)) => why,
            };
            if tries.is_over(arrived) {
                return Err(why);
            }
            tokio::time::sleep(REST).await;
        }
    }

    async fn fetch_rest(&mut self, file: &mut File, arrived: &mut u64) -> Result<(), Failed> {
        let asked = self.http.get(self.transfer.place.address.at(&self.path));
        let asked = match &self.tag {
            Some(tag) if *arrived > 0 => asked
                .header(RANGE, format!("bytes={arrived}-"))
                .header(IF_RANGE, tag),
            _ => asked,
        };
        let mut answer = answered(self.transfer.place, asked).await?;
        let length = answer.headers().get(CONTENT_LENGTH);
        let length: Option<u64> = length.and_then(|length| length.to_str().ok()?.parse().ok());
        let length = length.unwrap_or_default();
        match answer.status() {
            StatusCode::PARTIAL_CONTENT => {}
            StatusCode::OK => {
                *arrived = 0;
                self.size = length;
                let tag = answer.headers().get(ETAG);
                self.tag = tag.and_then(|tag| Some(tag.to_str().ok()?.to_string()));
                let emptied = file.set_len(0).and_then(|()| file.rewind());
                emptied.map_err(|error| Failed::Refused(not_written(&error)))?;
            }
            _ => return Err(Failed::Refused(answer.text().await.unwrap_or_default())),
        }
        while *arrived < self.size {
            if self.transfer.cancel.is_cancelled() {
                return Err(Failed::Refused(CANCELLED.to_string()));
            }
            let piece = timeout(LONGEST_SILENCE, answer.chunk()).await;
            let host = self.transfer.place.address.host();
            let silent = |_| Failed::Broken(problems::no_answer(&host));
            let piece = piece.map_err(silent)?;
            let piece = piece.map_err(|error| broken(self.transfer.place, &error))?;
            let Some(piece) = piece else {
                return Err(Failed::Broken(problems::no_answer(&host)));
            };
            let written = file.write_all(&piece);
            written.map_err(|error| Failed::Refused(not_written(&error)))?;
            *arrived += piece.len() as u64;
            (self.transfer.tell)(share(*arrived, self.size));
        }
        Ok(())
    }
}

fn not_written(error: &std::io::Error) -> String {
    format!("The video can't be written: {}.", trouble::reason(error))
}

//! One download. The bytes go to `<file>.part`, which only gets its name when its size and its hash
//! are right, so a model that is there is a whole one. A download that was cut off goes on where it
//! stopped, against the same file on the server.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::Duration;

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use reqwest::header::{CONTENT_RANGE, ETAG, HeaderMap, HeaderName, IF_RANGE, LAST_MODIFIED, RANGE};
use reqwest::{Client, Response, StatusCode};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use tokio::sync::watch;
use uncut_compat::json;
use uncut_media::Cancel;
use uncut_store::FileLock;

use crate::cache::hex;

/// A server that says nothing for this long is given up.
pub const PATIENCE: Duration = Duration::from_secs(60);
const READ_SIZE: usize = 1 << 20;
const CANCEL_CHECK: Duration = Duration::from_millis(50);

/// How someone ends a download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ending {
    /// What is there stays, for the next time.
    Pause,
    /// Nothing stays.
    Cancel,
}

pub struct Expected {
    pub bytes: u64,
    pub sha256: &'static str,
}

pub struct Download {
    pub url: String,
    pub file: PathBuf,
    /// Known for our own server's files only.
    pub expected: Option<Expected>,
    pub patience: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadError {
    Stopped,
    /// A sentence.
    Failed(String),
}

enum Trouble {
    Stopped,
    /// What is there isn't the beginning of the server's file.
    StartAgain,
    /// What came can't be the model.
    Wrong(String),
    Disk(io::Error),
    Failed(String),
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::Disk(error)
    }
}

/// How much has come, and how much there is.
pub type OnProgress<'a> = &'a mut dyn FnMut(u64, Option<u64>);

/// The download, until it's done or `ending` says to stop. Every Uncut shares the folder of the
/// models, so only one of them downloads a model.
pub(super) fn download(
    download: &Download,
    ending: watch::Receiver<Option<Ending>>,
    on_progress: OnProgress,
) -> Result<(), DownloadError> {
    let lock = FileLock::try_take(&download.part());
    if matches!(lock, Ok(None)) {
        let other =
            "Another Uncut window is downloading this model. Try again once it has finished.";
        return Err(DownloadError::Failed(other.to_owned()));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| DownloadError::Failed(error.to_string()))?;
    let mut attempt = Attempt { download, ending };
    let mut ended = runtime.block_on(attempt.run(on_progress));
    if matches!(ended, Err(Trouble::StartAgain)) {
        download.remove_part();
        ended = runtime.block_on(attempt.run(on_progress));
    }
    ended.map_err(|trouble| attempt.explain(trouble))
}

/// The same for one caller. What has come stays when it is cancelled, for the next time.
pub fn fetch(
    order: &Download,
    cancel: &Cancel,
    on_progress: OnProgress,
) -> Result<(), DownloadError> {
    let (ending, asked) = watch::channel(None);
    let is_over = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            while !is_over.load(Ordering::Relaxed) {
                if cancel.is_cancelled() {
                    ending.send_replace(Some(Ending::Pause));
                    return;
                }
                thread::sleep(CANCEL_CHECK);
            }
        });
        let ended = download(order, asked, on_progress);
        is_over.store(true, Ordering::Relaxed);
        ended
    })
}

struct Attempt<'a> {
    download: &'a Download,
    ending: watch::Receiver<Option<Ending>>,
}

/// What the server said of the file, so the rest is asked from the same one.
struct Origin {
    url: String,
    etag: Option<String>,
    modified: Option<String>,
}

impl Origin {
    fn read(path: &Path) -> Option<Self> {
        let stored = json::parse(&fs::read_to_string(path).ok()?).ok()?;
        let text = |key: &str| stored[key].as_str().map(str::to_owned);
        Some(Self {
            url: text("url")?,
            etag: text("etag"),
            modified: text("lastModified"),
        })
    }

    fn of(url: &str, headers: &HeaderMap) -> Self {
        let text = |name: HeaderName| {
            let value = headers.get(name)?.to_str().ok()?;
            Some(value.to_owned())
        };
        Self {
            url: url.to_owned(),
            etag: text(ETAG),
            modified: text(LAST_MODIFIED),
        }
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        let mut stored = Map::new();
        stored.insert("url".to_owned(), self.url.clone().into());
        for (key, value) in [("etag", &self.etag), ("lastModified", &self.modified)] {
            if let Some(value) = value {
                stored.insert(key.to_owned(), value.clone().into());
            }
        }
        fs::write(path, Value::from(stored).to_string())
    }

    /// What tells the server which file we have. A weak tag doesn't say that the bytes are the same.
    fn proof(&self) -> Option<&str> {
        let strong = self.etag.as_deref().filter(|tag| !tag.starts_with("W/"));
        strong.or(self.modified.as_deref())
    }
}

impl Download {
    fn part(&self) -> PathBuf {
        with_ending(&self.file, ".part")
    }

    fn origin(&self) -> PathBuf {
        with_ending(&self.file, ".part.json")
    }

    fn folder(&self) -> &Path {
        self.file.parent().unwrap_or(Path::new("/"))
    }

    fn remove_part(&self) {
        let _ = fs::remove_file(self.part());
        let _ = fs::remove_file(self.origin());
    }

    /// How many bytes are there already, and where they came from.
    fn begun(&self) -> (u64, Option<Origin>) {
        let have = fs::metadata(self.part()).map_or(0, |metadata| metadata.len());
        let origin = Origin::read(&self.origin());
        let is_whole = self
            .expected
            .as_ref()
            .is_some_and(|expected| have >= expected.bytes);
        let is_other = origin.as_ref().is_some_and(|origin| origin.url != self.url);
        if have > 0 && (is_whole || is_other) {
            self.remove_part();
            return (0, None);
        }
        (have, origin.filter(|_| have > 0))
    }
}

fn with_ending(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(ending);
    name.into()
}

enum Waited<T> {
    Done(T),
    Stopped,
    TooLong,
}

/// Waits for the server, but not for ever, and not when someone ends the download.
async fn waited<T>(
    ending: &mut watch::Receiver<Option<Ending>>,
    patience: Duration,
    work: impl Future<Output = T>,
) -> Waited<T> {
    let stopped = async {
        if ending.wait_for(Option::is_some).await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        biased;
        () = stopped => Waited::Stopped,
        done = tokio::time::timeout(patience, work) => match done {
            Ok(done) => Waited::Done(done),
            Err(_) => Waited::TooLong,
        },
    }
}

impl Attempt<'_> {
    fn check(&self) -> Result<(), Trouble> {
        if self.ending.borrow().is_some() {
            Err(Trouble::Stopped)
        } else {
            Ok(())
        }
    }

    async fn run(&mut self, on_progress: OnProgress<'_>) -> Result<(), Trouble> {
        self.check()?;
        fs::create_dir_all(self.download.folder())?;
        let (begun, origin) = self.download.begun();
        let mut response = self.ask(begun, origin.as_ref()).await?;
        let goes_on = goes_on_from(&response, begun)?;
        let have = if goes_on { begun } else { 0 };
        if !goes_on {
            let origin = Origin::of(&self.download.url, response.headers());
            origin.write(&self.download.origin())?;
        }
        let length = response.content_length().filter(|length| *length > 0);
        let expected = self.download.expected.as_ref();
        let total = expected
            .map(|expected| expected.bytes)
            .or(length.map(|length| have + length));

        let mut hash = Sha256::new();
        if goes_on {
            self.hash_part(&mut hash)?;
        }
        let mut part = OpenOptions::new()
            .create(true)
            .write(true)
            .append(goes_on)
            .truncate(!goes_on)
            .open(self.download.part())?;
        let mut received = have;
        on_progress(received, total);
        while let Some(chunk) = self.next_chunk(&mut response).await? {
            part.write_all(&chunk)?;
            hash.update(&*chunk);
            received += chunk.len() as u64;
            if let Some(total) = total.filter(|total| received > *total) {
                let why =
                    format!("The download is bigger than the model should be ({total} bytes).");
                return Err(Trouble::Wrong(why));
            }
            on_progress(received, total);
        }
        part.sync_all()?;
        self.check()?;
        self.accept(received, total, &hash.finalize())
    }

    async fn ask(&mut self, begun: u64, origin: Option<&Origin>) -> Result<Response, Trouble> {
        let client = Client::builder().build();
        let client = client.map_err(|error| unreachable_server(&error))?;
        let mut request = client.get(&self.download.url);
        if begun > 0 {
            request = request.header(RANGE, format!("bytes={begun}-"));
            if let Some(proof) = origin.and_then(Origin::proof) {
                request = request.header(IF_RANGE, proof);
            }
        }
        match waited(&mut self.ending, self.download.patience, request.send()).await {
            Waited::Stopped => Err(Trouble::Stopped),
            Waited::TooLong => {
                let why = "Couldn't reach the model server (no answer).";
                Err(Trouble::Failed(why.to_owned()))
            }
            Waited::Done(response) => response.map_err(|error| unreachable_server(&error)),
        }
    }

    async fn next_chunk(
        &mut self,
        response: &mut Response,
    ) -> Result<Option<impl Deref<Target = [u8]> + use<>>, Trouble> {
        let why = match waited(&mut self.ending, self.download.patience, response.chunk()).await {
            Waited::Stopped => return Err(Trouble::Stopped),
            Waited::Done(Ok(chunk)) => return Ok(chunk),
            Waited::TooLong => "nothing arrived for a minute".to_owned(),
            Waited::Done(Err(error)) => innermost(&error),
        };
        let why = format!("The download stopped: {why}. It resumes where it stopped next time.");
        Err(Trouble::Failed(why))
    }

    fn hash_part(&self, hash: &mut Sha256) -> Result<(), Trouble> {
        let mut part = File::open(self.download.part())?;
        let mut read = vec![0; READ_SIZE];
        loop {
            self.check()?;
            let count = part.read(&mut read)?;
            if count == 0 {
                return Ok(());
            }
            hash.update(&read[..count]);
        }
    }

    /// Gives the file its name when it's the one that was expected.
    fn accept(&self, received: u64, total: Option<u64>, hash: &[u8]) -> Result<(), Trouble> {
        if let Some(total) = total.filter(|total| *total != received) {
            let why = format!(
                "The download stopped at {received} of {total} bytes. It resumes where it stopped next time."
            );
            return Err(Trouble::Failed(why));
        }
        let expected = self.download.expected.as_ref();
        if expected.is_some_and(|expected| hex(hash) != expected.sha256) {
            let why = "The downloaded model is damaged (its checksum doesn't match). Try again.";
            return Err(Trouble::Wrong(why.to_owned()));
        }
        fs::rename(self.download.part(), &self.download.file)?;
        let _ = fs::remove_file(self.download.origin());
        Ok(())
    }

    /// Cleans up and says what happened.
    fn explain(&self, trouble: Trouble) -> DownloadError {
        let ending = *self.ending.borrow();
        if let Some(ending) = ending {
            if ending == Ending::Cancel {
                self.download.remove_part();
            }
            return DownloadError::Stopped;
        }
        DownloadError::Failed(match trouble {
            Trouble::Stopped => return DownloadError::Stopped,
            Trouble::StartAgain => {
                "The model server sent another part than the one that was asked.".to_owned()
            }
            Trouble::Failed(why) => why,
            Trouble::Wrong(why) => {
                self.download.remove_part();
                why
            }
            Trouble::Disk(error) => {
                if is_disk_full(&error) {
                    self.download.remove_part();
                }
                disk_sentence(&error, self.download.folder())
            }
        })
    }
}

/// Whether the answer goes on after the first `begun` bytes. The other answer is the whole file.
fn goes_on_from(response: &Response, begun: u64) -> Result<bool, Trouble> {
    let status = response.status();
    if status == StatusCode::RANGE_NOT_SATISFIABLE && begun > 0 {
        return Err(Trouble::StartAgain);
    }
    if !status.is_success() {
        return Err(Trouble::Failed(format!(
            "The model server answered {status}."
        )));
    }
    if status != StatusCode::PARTIAL_CONTENT {
        return Ok(false);
    }
    let range = response.headers().get(CONTENT_RANGE);
    let range = range
        .and_then(|range| range.to_str().ok())
        .unwrap_or_default();
    if begun == 0 || start_of_range(range) != Some(begun) {
        return Err(Trouble::StartAgain);
    }
    Ok(true)
}

/// 100 of `bytes 100-199/200`.
fn start_of_range(range: &str) -> Option<u64> {
    let (unit, rest) = range.split_once(' ')?;
    let (start, _) = rest.trim_start().split_once('-')?;
    let start = start.parse().ok()?;
    unit.eq_ignore_ascii_case("bytes").then_some(start)
}

fn unreachable_server(error: &reqwest::Error) -> Trouble {
    let why = innermost(error);
    Trouble::Failed(format!("Couldn't reach the model server: {why}"))
}

/// The cause that says the most: the last one.
fn innermost(error: &dyn std::error::Error) -> String {
    let mut cause = error;
    while let Some(deeper) = cause.source() {
        cause = deeper;
    }
    cause.to_string()
}

fn is_disk_full(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded
    )
}

fn disk_sentence(error: &io::Error, folder: &Path) -> String {
    let folder = folder.display();
    match error.kind() {
        _ if is_disk_full(error) => {
            "The disk is full. Free some space for the model, then try again.".to_owned()
        }
        ErrorKind::PermissionDenied => format!("Uncut isn't allowed to write in {folder}."),
        ErrorKind::ReadOnlyFilesystem => format!("{folder} is read-only."),
        _ => error.to_string(),
    }
}

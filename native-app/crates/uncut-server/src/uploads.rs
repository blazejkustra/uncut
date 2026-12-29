//! Files that a window on another computer sends into the open project. Each lies hidden in
//! `media/uploads` until all of it is there, so one that broke off goes on where it stopped, also
//! after the server was started again.

mod known;

use std::collections::{HashSet, VecDeque};
use std::io::{self, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::body::Body;
use axum::http::StatusCode;
use futures_util::StreamExt;
use tokio::fs::{self, OpenOptions};
use tokio::io::{AsyncSeekExt, AsyncWriteExt, BufWriter};
use tokio::time::timeout;
use uncut_compat::trouble;
use uncut_store::LeadsOut;
use uuid::Uuid;

pub(crate) use self::known::{Looks, digest_of};
use crate::service::Shown;
use crate::whole_files::link_new;

const FOLDER: &str = "media/uploads";
const BROKE_OFF: &str = "the connection broke off";
const LARGEST: u64 = 16 * 1024 * 1024 * 1024;
const LONGEST_NAME: usize = 200;
const LONGEST_EXTENSION: usize = 12;
const MOST_OF_ONE_NAME: u32 = 1000;
const FINISHED_KEPT: usize = 64;
/// A sender that says nothing for this long is gone.
const SILENCE: Duration = Duration::from_secs(30);
/// After this nobody goes on with an upload that broke off.
const LEFT_BEHIND: Duration = Duration::from_secs(2 * 24 * 60 * 60);
const BUFFER: usize = 1024 * 1024;

const NO_PROJECT: &str = "Open a project first: uploads go into its media folder.";
const LEADS_OUT: &str =
    "The project's media folder points outside the project, so nothing was uploaded.";

pub(crate) type Failed = (StatusCode, String);

pub(crate) struct Uploads {
    shown: Arc<Shown>,
    largest: u64,
    running: Mutex<HashSet<String>>,
    /// An answer that got lost on the way is given again.
    finished: Mutex<VecDeque<(String, PathBuf)>>,
}

/// One part of a file. All of them together are `size` bytes.
pub(crate) struct Part<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub size: u64,
    pub offset: u64,
}

pub(crate) enum Progress {
    Arrived(u64),
    Finished(PathBuf),
}

struct Running<'a>(&'a Uploads, String);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        locked(&self.0.running).remove(&self.1);
    }
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Uploads {
    pub fn new(shown: Arc<Shown>) -> Self {
        let asked = std::env::var("UNCUT_UPLOAD_MAX_BYTES").ok();
        let asked = asked.and_then(|bytes| bytes.parse().ok());
        Self {
            shown,
            largest: asked.filter(|bytes| *bytes > 0).unwrap_or(LARGEST),
            running: Mutex::default(),
            finished: Mutex::default(),
        }
    }

    /// A whole file in one request. Nothing is left of one that breaks off.
    pub async fn receive(
        &self,
        name: &str,
        size: Option<u64>,
        body: Body,
    ) -> Result<PathBuf, Failed> {
        if size.is_some_and(|size| size > self.largest) {
            return Err(self.too_large());
        }
        let folder = self.folder()?;
        let part = part_file(&folder, &Uuid::new_v4().simple().to_string());
        let received = match self.append(&part, 0, self.largest, body).await {
            Ok(_) => name_it(part.clone(), folder, safe_name(name)).await,
            Err(failed) => Err(failed),
        };
        if received.is_err() {
            let _ = fs::remove_file(&part).await;
        }
        received
    }

    /// The file of the open project that is the one that would be sent.
    pub async fn known(&self, wanted: Looks) -> Option<PathBuf> {
        let open = self.shown.project()?;
        let looking =
            tokio::task::spawn_blocking(move || known::among(&open.project, &open.folder, &wanted));
        looking.await.ok()?
    }

    /// How much of an upload is there.
    pub async fn progress(&self, id: &str) -> Result<Progress, Failed> {
        check_id(id)?;
        if let Some(path) = self.finished(id) {
            return Ok(Progress::Finished(path));
        }
        let arrived = fs::metadata(part_file(&self.folder()?, id)).await;
        Ok(Progress::Arrived(arrived.map_or(0, |part| part.len())))
    }

    /// Adds a part at the end of what is there.
    pub async fn receive_part(&self, part: Part<'_>, body: Body) -> Result<Progress, Failed> {
        check_id(part.id)?;
        if let Some(path) = self.finished(part.id) {
            return Ok(Progress::Finished(path));
        }
        if part.size > self.largest {
            return Err(self.too_large());
        }
        let _running = self.begin(part.id)?;
        let folder = self.folder()?;
        if part.offset == 0 {
            remove_left_behind(&folder).await;
        }
        let file = part_file(&folder, part.id);
        let arrived = fs::metadata(&file).await.map_or(0, |file| file.len());
        if arrived != part.offset {
            let message = format!("The upload is at {arrived} bytes.");
            return Err((StatusCode::CONFLICT, message));
        }
        let arrived = self.append(&file, arrived, part.size, body).await?;
        if arrived < part.size {
            return Ok(Progress::Arrived(arrived));
        }
        let path = name_it(file, folder, safe_name(part.name)).await?;
        let mut finished = locked(&self.finished);
        finished.push_back((part.id.to_string(), path.clone()));
        if finished.len() > FINISHED_KEPT {
            finished.pop_front();
        }
        Ok(Progress::Finished(path))
    }

    pub async fn cancel(&self, id: &str) -> Result<(), Failed> {
        check_id(id)?;
        let _ = fs::remove_file(part_file(&self.folder()?, id)).await;
        Ok(())
    }

    fn begin(&self, id: &str) -> Result<Running<'_>, Failed> {
        if !locked(&self.running).insert(id.to_string()) {
            let message = "This upload is still running.".to_string();
            return Err((StatusCode::CONFLICT, message));
        }
        Ok(Running(self, id.to_string()))
    }

    fn finished(&self, id: &str) -> Option<PathBuf> {
        let finished = locked(&self.finished);
        let (_, path) = finished.iter().find(|(known, _)| known == id)?;
        Some(path.clone())
    }

    fn folder(&self) -> Result<PathBuf, Failed> {
        let no_project = || (StatusCode::CONFLICT, NO_PROJECT.to_string());
        let project = self.shown.folder().ok_or_else(no_project)?;
        uncut_store::folder_in_project(&project, FOLDER).map_err(|error| {
            if LeadsOut::is_why(&error) {
                (StatusCode::FORBIDDEN, LEADS_OUT.to_string())
            } else {
                not_saved(&error)
            }
        })
    }

    /// Keeps what came when the sender goes away.
    async fn append(&self, file: &Path, offset: u64, most: u64, body: Body) -> Result<u64, Failed> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(false);
        let mut file = options
            .open(file)
            .await
            .map_err(|error| not_saved(&error))?;
        let at_end = file.seek(SeekFrom::Start(offset)).await;
        at_end.map_err(|error| not_saved(&error))?;
        let mut file = BufWriter::with_capacity(BUFFER, file);
        let mut arrived = offset;
        let mut pieces = body.into_data_stream();
        let end = loop {
            match timeout(SILENCE, pieces.next()).await {
                Err(_) => break Err(stopped("nothing came any more")),
                Ok(None) => break Ok(()),
                Ok(Some(Err(_))) => break Err(stopped(BROKE_OFF)),
                Ok(Some(Ok(piece))) if arrived + piece.len() as u64 > most => {
                    break Err(self.too_large());
                }
                Ok(Some(Ok(piece))) => {
                    if let Err(error) = file.write_all(&piece).await {
                        break Err(not_saved(&error));
                    }
                    arrived += piece.len() as u64;
                }
            }
        };
        file.flush().await.map_err(|error| not_saved(&error))?;
        end.map(|()| arrived)
    }

    fn too_large(&self) -> Failed {
        let megabytes = self.largest.div_ceil(1024 * 1024);
        let message = format!("That file is larger than this server takes ({megabytes} MB).");
        (StatusCode::PAYLOAD_TOO_LARGE, message)
    }
}

fn stopped(why: &str) -> Failed {
    let message = format!("The upload stopped: {why}.");
    (StatusCode::BAD_REQUEST, message)
}

fn not_saved(error: &io::Error) -> Failed {
    let message = format!("Couldn't save the upload: {}.", trouble::reason(error));
    (StatusCode::INTERNAL_SERVER_ERROR, message)
}

fn check_id(id: &str) -> Result<(), Failed> {
    let is_plain = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    if id.len() == 32 && id.bytes().all(is_plain) {
        return Ok(());
    }
    Err((StatusCode::NOT_FOUND, "Not found".to_string()))
}

fn part_file(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!(".upload-{id}.part"))
}

async fn remove_left_behind(folder: &Path) {
    let Ok(mut entries) = fs::read_dir(folder).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(".upload-") || !name.ends_with(".part") {
            continue;
        }
        let changed = entry.metadata().await.and_then(|part| part.modified());
        let age = changed.ok().and_then(|changed| changed.elapsed().ok());
        if age.is_some_and(|age| age > LEFT_BEHIND) {
            let _ = fs::remove_file(entry.path()).await;
        }
    }
}

/// Gives the whole file its name, or the next one that is free.
async fn name_it(part: PathBuf, folder: PathBuf, name: String) -> Result<PathBuf, Failed> {
    let naming = tokio::task::spawn_blocking(move || {
        for number in 1..MOST_OF_ONE_NAME {
            let target = folder.join(numbered(&name, number));
            if link_new(&part, &target)? {
                std::fs::remove_file(&part)?;
                return Ok(Some(target));
            }
        }
        std::fs::remove_file(&part)?;
        Ok(None)
    });
    let named = naming.await.unwrap_or_else(|error| Err(error.into()));
    let named: Option<PathBuf> = named.map_err(|error: io::Error| not_saved(&error))?;
    named.ok_or_else(|| {
        let message = "Too many files with that name in media/uploads.";
        (StatusCode::CONFLICT, message.to_string())
    })
}

/// "clip.mov", then "clip 2.mov"
fn numbered(name: &str, number: u32) -> String {
    if number == 1 {
        return name.to_string();
    }
    let (stem, extension) = split(name);
    format!("{stem} {number}{extension}")
}

/// The extension keeps its dot.
fn split(name: &str) -> (&str, &str) {
    let dot = name.rfind('.').filter(|dot| *dot > 0);
    name.split_at(dot.unwrap_or(name.len()))
}

/// The last part of a path, as a name that is neither hidden nor too long.
fn safe_name(asked: &str) -> String {
    let last = asked.rsplit(['/', '\\']).find(|part| !part.is_empty());
    let kept = last.unwrap_or_default().chars();
    let kept: String = kept.filter(|it| !it.is_control() && *it != ':').collect();
    let name = kept.trim_start_matches('.').trim();
    if name.is_empty() {
        return "upload".to_string();
    }
    if name.len() <= LONGEST_NAME {
        return name.to_string();
    }
    let (stem, extension) = split(name);
    let extension: String = extension.chars().take(LONGEST_EXTENSION).collect();
    let end = stem.floor_char_boundary(LONGEST_NAME - extension.len());
    format!("{}{extension}", &stem[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_short_visible_and_no_path() {
        for (asked, name) in [
            ("clip.mov", "clip.mov"),
            ("../../etc/passwd", "passwd"),
            ("C:\\footage\\a.mp4", "a.mp4"),
            ("..hidden", "hidden"),
            ("a\u{0}b:\n.mov", "ab.mov"),
            ("...", "upload"),
            ("", "upload"),
        ] {
            assert_eq!(safe_name(asked), name, "{asked:?}");
        }
        let long = safe_name(&format!("{}.mov", "ż".repeat(300)));
        assert!(
            long.len() <= LONGEST_NAME && long.ends_with("ż.mov"),
            "{long}"
        );
        assert_eq!(numbered("clip.mov", 2), "clip 2.mov");
    }
}

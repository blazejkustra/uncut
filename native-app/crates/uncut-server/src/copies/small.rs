//! The small copies of the open project's heavy videos.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use uncut_media::tools::{Hold, Reins, Tools};
use uncut_media::{
    Cancel, CopyFileState, Makers, MediaError, MediaKind, SmallCopy, Weight, copies_in,
    copy_time_limit, file_key, make_small_copy, weigh,
};
use uncut_model::Media;
use uncut_protocol::{ProxyPhase, ProxyState};

use super::runs::NoCopy;
use super::table::{Copy, Needed, Turn};
use crate::service::ShownProject;

/// The length of the key in the name of a copy.
const KEY_LENGTH: usize = 12;

pub(super) struct Small {
    pub media_id: String,
    folder: PathBuf,
    path: PathBuf,
    key: String,
    weight: Weight,
}

impl Copy for Small {
    const TURN: Turn = Turn::Small;

    fn is(&self, other: &Self) -> bool {
        (&self.folder, &self.media_id, &self.key) == (&other.folder, &other.media_id, &other.key)
    }

    fn describe(&self) -> ProxyState {
        ProxyState {
            media_id: self.media_id.clone(),
            phase: ProxyPhase::Queued,
            key: Some(self.key.clone()),
            progress: None,
            waiting: None,
            error: None,
            reverse: None,
            vision: None,
        }
    }
}

impl Small {
    fn copy(&self) -> SmallCopy<'_> {
        SmallCopy {
            project: &self.folder,
            media_id: &self.media_id,
            path: &self.path,
            key: &self.key,
        }
    }

    /// The finished copy, unless the footage has changed since.
    pub fn find(&self) -> Option<PathBuf> {
        let is_current = self.weight.key(&self.path).ok()? == self.key;
        self.copy().find().filter(|_| is_current)
    }

    pub fn make(
        &self,
        makers: &Makers,
        cancel: &Cancel,
        hold: &Hold,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<(), NoCopy> {
        let reins = Reins {
            cancel: cancel.clone(),
            hold: hold.clone(),
            limit: copy_time_limit(self.weight.seconds),
        };
        let made = make_small_copy(makers, &self.copy(), &self.weight, &reins, on_progress);
        made.map(drop).map_err(|error| match error {
            MediaError::Cancelled => NoCopy::Cancelled,
            MediaError::MissingTool("ffmpeg") => NoCopy::Failed("ffmpeg isn't installed.".into()),
            error => {
                tracing::warn!("no small copy of {}: {error}", self.path.display());
                NoCopy::Failed("ffmpeg couldn't make a proxy of this file.".into())
            }
        })
    }
}

/// What is known of the videos by their paths, for the versions of the files with these keys.
/// Reading one takes a moment, and every edit asks for all of them.
#[derive(Default)]
pub(super) struct Weights(Mutex<Known>);

type Known = HashMap<PathBuf, (String, Option<Weight>)>;

impl Weights {
    fn of(&self, tools: &Tools, path: &Path) -> Option<Weight> {
        let version = file_key(path).ok()?;
        let known = self.known().get(path).cloned();
        if let Some((_, weight)) = known.filter(|(known, _)| *known == version) {
            return weight;
        }
        let weight = weigh(tools, path);
        let weight = weight.inspect_err(|error| tracing::info!("{}: {error}", path.display()));
        let weight = weight.ok();
        let read = (version, weight.clone());
        self.known().insert(path.to_path_buf(), read);
        weight
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The copies that a project needs, and those that it has.
    pub fn needed(&self, tools: &Tools, open: &ShownProject) -> Vec<Needed<Small>> {
        let media = open.project.media.iter();
        let videos = media.filter(|media| media.kind == MediaKind::Video);
        let needed = videos.filter_map(|media| self.small_copy(tools, &open.folder, media));
        let needed: Vec<_> = needed.collect();
        let is_listed = |path: &PathBuf| {
            let mut media = open.project.media.iter();
            media.any(|media| open.folder.join(&media.path) == *path)
        };
        self.known().retain(|path, _| is_listed(path));
        needed
    }

    fn small_copy(&self, tools: &Tools, folder: &Path, media: &Media) -> Option<Needed<Small>> {
        let path = folder.join(&media.path);
        let weight = self.of(tools, &path)?;
        let small = Small {
            media_id: media.id.clone(),
            folder: folder.to_path_buf(),
            key: weight.key(&path).ok()?,
            path,
            weight,
        };
        let is_there = small.copy().find().is_some();
        (is_there || small.weight.needs_copy).then_some(Needed {
            copy: small,
            is_there,
        })
    }
}

/// Removes what nobody finished, and copies of older versions of the project's media. Those of
/// media it doesn't list stay: an undo may bring them back.
pub(super) fn sweep(open: &ShownProject, needed: &[Needed<Small>]) {
    for file in copies_in(&open.folder, &SmallCopy::folder(&open.folder)) {
        let is_old = || {
            let is_listed = media_of(&file.name)
                .is_some_and(|id| open.project.media.iter().any(|media| media.id == id));
            let mut needed = needed.iter();
            is_listed && !needed.any(|needed| needed.copy.copy().name() == file.name)
        };
        match file.state {
            CopyFileState::BeingMade => {}
            CopyFileState::Abandoned => super::remove(&file),
            CopyFileState::Finished if is_old() => super::remove(&file),
            CopyFileState::Finished => {}
        }
    }
}

/// The media in `<id>--<key>.mp4`.
fn media_of(name: &str) -> Option<&str> {
    let (id, key) = name.strip_suffix(".mp4")?.rsplit_once("--")?;
    let is_digit = |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    (key.len() == KEY_LENGTH && key.bytes().all(is_digit)).then_some(id)
}

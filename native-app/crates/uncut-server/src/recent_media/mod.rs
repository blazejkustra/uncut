//! The media of every project on this computer, so that a take of one can be used in another.

mod entry;
mod reuse;
mod search;

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use uncut_compat::json;
use uncut_compat::trouble;
use uncut_protocol::{
    Answer, RecentMedia, RecentMediaFound, RecentMediaImported, RecentMediaSearch, Refusal,
};
use uncut_store::{FileLock, Recents, write_atomic};

use crate::imports::Brought;
use crate::paths::{name_of, plain};
use crate::refusals;
use crate::service::{Core, OpeningId, Shown, ShownProject};
pub(crate) use entry::id_of;
use entry::{Entry, Listed};
pub(crate) use reuse::reuse;
use search::Open;

const MOST_KEPT: usize = 500;

pub(crate) struct RecentMediaIndex {
    file: PathBuf,
    pictures: PathBuf,
    recents: Recents,
    shown: Arc<Shown>,
    /// Two of these at once would read every project twice.
    refreshing: Mutex<()>,
}

impl RecentMediaIndex {
    pub fn new(data_folder: &Path, shown: Arc<Shown>) -> Self {
        Self {
            file: data_folder.join("media-index.json"),
            pictures: data_folder.join("media-index").join("thumbs"),
            recents: Recents::in_folder(data_folder),
            shown,
            refreshing: Mutex::default(),
        }
    }

    /// The picture of a media. Ids that aren't of this index have none.
    pub fn picture(&self, id: &str) -> Option<PathBuf> {
        let is_id = id.len() == 16 && id.bytes().all(|digit| b"0123456789abcdef".contains(&digit));
        is_id.then(|| self.pictures.join(format!("{id}.jpg")))
    }

    /// What the open project doesn't have already.
    fn search(&self, asked: &RecentMediaSearch) -> Vec<RecentMedia> {
        let entries = self.refreshed();
        let open = self.shown.project();
        let open = open.map(|open| what_it_has(&open)).unwrap_or_default();
        let found = search::found(&entries, asked, &open).into_iter();
        found.map(|entry| entry.media).collect()
    }

    fn entry(&self, id: &str) -> Option<RecentMedia> {
        let mut entries = self.refreshed().into_iter();
        let entry = entries.find(|entry| entry.media.id == id)?;
        Some(entry.media)
    }

    /// Reads the projects again. The newest media are first.
    fn refreshed(&self) -> Vec<Entry> {
        let _refreshing = self.refreshing.lock();
        let _refreshing = _refreshing.unwrap_or_else(PoisonError::into_inner);
        let projects = self.projects();
        let mut entries = Vec::new();
        let mut known = HashSet::new();
        for entry in projects
            .iter()
            .flat_map(|project| Entry::all_of(project, &self.pictures))
        {
            if known.insert(entry.media.id.clone()) {
                entries.push(entry);
            }
        }
        let folders: HashSet<_> = projects.iter().map(|project| &*project.folder).collect();
        let _lock = FileLock::wait(&self.file);
        let before = fs::read_to_string(&self.file).unwrap_or_default();
        let kept = entries_in(&before).into_iter().filter(|entry| {
            let media = &entry.media;
            !folders.contains(Path::new(&media.project.dir))
                && Path::new(&media.path).exists()
                && known.insert(media.id.clone())
        });
        entries.extend(kept);
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.time()));
        entries.truncate(MOST_KEPT);
        if let Err(error) = self.save(&entries, &before) {
            tracing::warn!("the index of recent media couldn't be saved: {error}");
        }
        entries
    }

    fn save(&self, entries: &[Entry], before: &str) -> io::Result<()> {
        let document = json!({ "version": 1, "entries": entries });
        let text = json::stringify_pretty(&json::canonical(document), 1) + "\n";
        if text == before {
            return Ok(());
        }
        write_atomic(&self.file, &text)
    }

    /// Those opened lately, and the one that is open.
    fn projects(&self) -> Vec<Listed> {
        let recents = self.recents.all().into_iter();
        let recents = recents.filter(|recent| !recent.is_missing);
        let listed = recents.map(|recent| Listed {
            folder: recent.folder,
            name: recent.name,
        });
        let mut listed: Vec<_> = listed.collect();
        let open = self.shown.folder();
        let open = open.filter(|open| listed.iter().all(|project| project.folder != *open));
        listed.extend(open.map(|folder| Listed {
            name: name_of(&folder.with_extension("")),
            folder,
        }));
        listed
    }
}

fn entries_in(text: &str) -> Vec<Entry> {
    let mut document: Value = serde_json::from_str(text).unwrap_or_default();
    let entries = document["entries"].take();
    let Value::Array(entries) = entries else {
        return Vec::new();
    };
    let entries = entries.into_iter();
    entries
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .collect()
}

fn what_it_has(open: &ShownProject) -> Open {
    let media = open.project.media.iter();
    let files = media.map(|media| plain(&open.folder.join(&media.path)));
    Open {
        files: files.collect(),
        folder: Some(open.folder.clone()),
    }
}

pub(crate) fn find(core: &Core, asked: RecentMediaSearch) -> Answer<RecentMediaFound> {
    let index = Arc::clone(&core.recent_media);
    core.off_the_loop(move || {
        Ok(RecentMediaFound {
            entries: index.search(&asked),
        })
    })
}

/// Brings a media of another project into the open one.
pub(crate) fn import(core: &Arc<Core>, id: String) -> Answer<RecentMediaImported> {
    let opening = core.project.ask(|desk| Ok(desk.opening()));
    let core = Arc::clone(core);
    let index = Arc::clone(&core.recent_media);
    let finding = core
        .runtime
        .spawn_blocking(move || index.entry(&id).ok_or_else(refusals::no_recent_media));
    Box::pin(async move {
        let entry = finding.await.map_err(|_| refusals::closing())??;
        let opening = opening.await?;
        let opening = opening.ok_or_else(refusals::no_project_to_import_into)?;
        bring(&core, opening, entry).await
    })
}

async fn bring(
    core: &Core,
    opening: OpeningId,
    entry: RecentMedia,
) -> Result<RecentMediaImported, Refusal> {
    let (file, folder) = (PathBuf::from(&entry.path), opening.folder.clone());
    let copying = core.runtime.spawn_blocking(move || reuse(&file, &folder));
    let reused = copying.await.map_err(|_| refusals::closing())?;
    let reused = reused.map_err(|error| {
        refusals::not_brought(&format!(
            "Couldn't copy {}: {}.",
            entry.name,
            trouble::reason(&error)
        ))
    })?;
    let brought = Brought::new(
        entry.name.clone(),
        "media.reuse",
        [
            ("origin", Some(json!(entry.origin))),
            ("from", Some(entry.project.name.into())),
            ("device", entry.device.map(Value::from)),
            ("app", entry.app.map(Value::from)),
        ],
    );
    let brought = core.imports.bring(opening, reused.path, brought, None);
    let taken = brought
        .await
        .map_err(|problem| refusals::not_brought(&problem))?;
    Ok(RecentMediaImported {
        media_id: taken.media.map(|media| media.id),
        name: entry.name,
        copied: reused.is_copy,
    })
}

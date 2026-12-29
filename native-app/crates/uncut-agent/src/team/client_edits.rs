//! The edits that count as a client's own, also those of calls that it cancelled.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use uncut_model::FolderId;

/// Revisions of projects, by the identity of the folder: a renamed project is the same one.
pub type ByFolder = HashMap<String, BTreeSet<i64>>;

#[derive(Debug, Default)]
pub struct ClientEdits(Mutex<ByFolder>);

impl ClientEdits {
    pub fn all(&self) -> ByFolder {
        self.known().clone()
    }

    pub fn extend(&self, more: ByFolder) {
        let mut known = self.known();
        for (folder, revisions) in more {
            known.entry(folder).or_default().extend(revisions);
        }
    }

    fn known(&self) -> MutexGuard<'_, ByFolder> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Those of one project.
#[derive(Clone, Debug)]
pub(super) struct OfClient {
    edits: Arc<ClientEdits>,
    folder: Option<String>,
}

impl OfClient {
    pub fn new(edits: &Arc<ClientEdits>, folder: &Path) -> Self {
        Self {
            edits: Arc::clone(edits),
            folder: FolderId::of(folder).ok().map(|id| id.to_string()),
        }
    }

    pub fn add(&self, revision: i64) {
        if let Some(folder) = &self.folder {
            let mut known = self.edits.known();
            known.entry(folder.clone()).or_default().insert(revision);
        }
    }

    pub fn revisions(&self) -> HashSet<i64> {
        let known = self.edits.known();
        let own = self.folder.as_ref().and_then(|folder| known.get(folder));
        own.into_iter().flatten().copied().collect()
    }
}

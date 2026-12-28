//! Which revisions of which project a client made. It brings them along when it takes one back: the
//! program that has the project by then may be another one.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};
use uncut_model::is_same_folder;

use super::route::meta_of;

const EDITS: &str = "uncut/edits";
const TAKE_BACK: [&str; 2] = ["project_undo", "project_redo"];

type ByProject = HashMap<PathBuf, BTreeSet<i64>>;

#[derive(Debug, Default)]
pub(super) struct OwnEdits(Mutex<ByProject>);

impl OwnEdits {
    pub fn add_to(&self, message: &mut Value) {
        let name = message["params"]["name"].as_str().unwrap_or_default();
        if TAKE_BACK.contains(&name) {
            let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            meta_of(&mut message["params"]).insert(EDITS.into(), json!(*known));
        }
    }

    /// Keeps the new ones of an answer. The client doesn't get to see them.
    pub fn take_from(&self, answer: &mut Value) {
        let Some(result) = answer.get_mut("result").and_then(Value::as_object_mut) else {
            return;
        };
        let Some(meta) = result.get_mut("_meta").and_then(Value::as_object_mut) else {
            return;
        };
        let new = meta.remove(EDITS).unwrap_or_default();
        if meta.is_empty() {
            result.remove("_meta");
        }
        let new: ByProject = serde_json::from_value(new).unwrap_or_default();
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for (folder, revisions) in new {
            known.entry(folder).or_default().extend(revisions);
        }
    }
}

/// The client's edits of a project, as its message says.
pub(super) fn earlier(params: &Value, folder: &Path) -> HashSet<i64> {
    let said = params["_meta"][EDITS].clone();
    let said: ByProject = serde_json::from_value(said).unwrap_or_default();
    let of_project = said
        .into_iter()
        .filter(|(known, _)| is_same_folder(known, folder));
    of_project.flat_map(|(_, revisions)| revisions).collect()
}

pub(super) fn add_new(result: &mut Value, folder: &Path, revisions: Vec<i64>) {
    if !revisions.is_empty() {
        let new = ByProject::from([(folder.to_path_buf(), revisions.into_iter().collect())]);
        meta_of(result).insert(EDITS.into(), json!(new));
    }
}

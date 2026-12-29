//! Which edits a client made. The program that has the project keeps them as they are made and tells
//! them with every answer. The client brings them along when it takes one back: another program may
//! have the project by then.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use uncut_agent::{ByFolder, ClientEdits};

use super::route::meta_of;

const EDITS: &str = "uncut/edits";
const CLIENT: &str = "uncut/client";
const TAKE_BACK: [&str; 2] = ["project_undo", "project_redo"];

/// Of the clients whose calls this program answered.
#[derive(Debug, Default)]
pub(crate) struct Clients(Mutex<HashMap<String, Arc<ClientEdits>>>);

impl Clients {
    /// With what the message says of earlier ones.
    pub fn edits_of(&self, params: &Value) -> Arc<ClientEdits> {
        let meta = &params["_meta"];
        let edits = match meta[CLIENT].as_str() {
            Some(client) => {
                let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                Arc::clone(known.entry(client.to_string()).or_default())
            }
            None => Arc::default(),
        };
        edits.extend(edits_in(&meta[EDITS]));
        edits
    }
}

pub(super) fn add_to(message: &mut Value, client: &str, edits: &ClientEdits) {
    let name = message["params"]["name"].as_str().unwrap_or_default();
    let is_back = TAKE_BACK.contains(&name);
    let meta = meta_of(&mut message["params"]);
    meta.insert(CLIENT.into(), client.into());
    if is_back {
        meta.insert(EDITS.into(), json!(edits.all()));
    }
}

/// Keeps those of an answer. The client doesn't get to see them.
pub(super) fn take_from(answer: &mut Value, edits: &ClientEdits) {
    let Some(result) = answer.get_mut("result").and_then(Value::as_object_mut) else {
        return;
    };
    let Some(meta) = result.get_mut("_meta").and_then(Value::as_object_mut) else {
        return;
    };
    let told = meta.remove(EDITS).unwrap_or_default();
    if meta.is_empty() {
        result.remove("_meta");
    }
    edits.extend(edits_in(&told));
}

pub(super) fn tell(result: &mut Value, edits: &ClientEdits) {
    let all = edits.all();
    if !all.is_empty() {
        meta_of(result).insert(EDITS.into(), json!(all));
    }
}

fn edits_in(value: &Value) -> ByFolder {
    serde_json::from_value(value.clone()).unwrap_or_default()
}

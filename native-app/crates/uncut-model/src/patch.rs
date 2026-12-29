//! The patches `history.db` stores: how one state of a project becomes the next.

pub(crate) mod projects;

use serde_json::{Value, json};
use uncut_compat::json::{self, Object};

/// Changes in the order they apply. Paths are lists of object keys and list indexes.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch(Vec<Change>);

#[derive(Clone, Debug, PartialEq)]
struct Change {
    path: Vec<Step>,
    action: Action,
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Key(String),
    Index(usize),
}

#[derive(Clone, Debug, PartialEq)]
enum Action {
    Set(Value),
    Delete,
    Splice {
        at: usize,
        removed: usize,
        added: Vec<Value>,
    },
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum PatchError {
    #[error("not a patch: {0}")]
    Malformed(&'static str),
    #[error("patch path doesn't exist at \"{0}\"")]
    MissingPath(String),
    #[error("patch splice on something that isn't a list")]
    NotAList,
    #[error("patch can't delete the whole document")]
    DeletesDocument,
    #[error("patch path doesn't lead to an object")]
    NotAnObject,
    #[error("patch delete inside a list")]
    DeletesInList,
}

impl Patch {
    pub fn from_value(value: &Value) -> Result<Self, PatchError> {
        let changes = value
            .as_array()
            .ok_or(PatchError::Malformed("expected a list"))?;
        changes
            .iter()
            .map(Change::from_value)
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub fn to_value(&self) -> Value {
        self.0.iter().map(Change::to_value).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The patch that turns one value into another.
    pub fn between(before: &Value, after: &Value) -> Self {
        let mut changes = Vec::new();
        compare(before, after, &mut Vec::new(), &mut changes);
        Self(changes)
    }

    pub fn apply(&self, mut document: Value) -> Result<Value, PatchError> {
        for change in &self.0 {
            change.apply(&mut document)?;
        }
        Ok(document)
    }
}

impl Change {
    fn from_value(value: &Value) -> Result<Self, PatchError> {
        let path = value
            .get("p")
            .and_then(Value::as_array)
            .ok_or(PatchError::Malformed("a change needs a path"))?;
        Ok(Self {
            path: path
                .iter()
                .map(Step::from_value)
                .collect::<Result<_, _>>()?,
            action: Action::from_value(value)?,
        })
    }

    fn to_value(&self) -> Value {
        let path: Vec<_> = self.path.iter().map(Step::to_value).collect();
        match &self.action {
            Action::Set(value) => json!({"p": path, "v": value}),
            Action::Delete => json!({"p": path, "d": 1}),
            Action::Splice { at, removed, added } => json!({"p": path, "s": [at, removed, added]}),
        }
    }

    fn apply(&self, document: &mut Value) -> Result<(), PatchError> {
        if let Action::Splice { at, removed, added } = &self.action {
            let list = follow(document, &self.path)?;
            let list = list.as_array_mut().ok_or(PatchError::NotAList)?;
            let start = (*at).min(list.len());
            let end = (start + removed).min(list.len());
            list.splice(start..end, added.iter().cloned());
            return Ok(());
        }
        let Some((last, parents)) = self.path.split_last() else {
            return match &self.action {
                Action::Set(value) => {
                    *document = value.clone();
                    Ok(())
                }
                _ => Err(PatchError::DeletesDocument),
            };
        };
        match (follow(document, parents)?, &self.action) {
            (Value::Object(object), Action::Set(value)) => {
                json::insert(object, &last.key(), value.clone());
                Ok(())
            }
            (Value::Object(object), _) => {
                object.shift_remove(&last.key());
                Ok(())
            }
            (Value::Array(list), Action::Set(value)) => set_in_list(list, last, value),
            (Value::Array(_), _) => Err(PatchError::DeletesInList),
            _ => Err(PatchError::NotAnObject),
        }
    }
}

fn set_in_list(list: &mut Vec<Value>, step: &Step, value: &Value) -> Result<(), PatchError> {
    match step.index() {
        Some(index) if index < list.len() => list[index] = value.clone(),
        Some(index) if index == list.len() => list.push(value.clone()),
        _ => return Err(PatchError::MissingPath(step.key())),
    }
    Ok(())
}

impl Step {
    fn from_value(value: &Value) -> Result<Self, PatchError> {
        match value {
            Value::String(key) => Ok(Self::Key(key.clone())),
            Value::Number(index) => index
                .as_u64()
                .map(|index| Self::Index(index as usize))
                .ok_or(PatchError::Malformed("a list index is a whole number")),
            _ => Err(PatchError::Malformed("a path holds keys and indexes")),
        }
    }

    fn to_value(&self) -> Value {
        match self {
            Self::Key(key) => json!(key),
            Self::Index(index) => json!(index),
        }
    }

    fn key(&self) -> String {
        match self {
            Self::Key(key) => key.clone(),
            Self::Index(index) => index.to_string(),
        }
    }

    fn index(&self) -> Option<usize> {
        match self {
            Self::Key(key) => key.parse().ok(),
            Self::Index(index) => Some(*index),
        }
    }
}

impl Action {
    fn from_value(change: &Value) -> Result<Self, PatchError> {
        if let Some(splice) = change.get("s") {
            return Self::splice(splice)
                .ok_or(PatchError::Malformed("a splice is [at, count, items]"));
        }
        match change.get("v") {
            Some(value) => Ok(Self::Set(value.clone())),
            None if change.get("d").is_some() => Ok(Self::Delete),
            None => Err(PatchError::Malformed("a change sets, deletes or splices")),
        }
    }

    fn splice(splice: &Value) -> Option<Self> {
        Some(Self::Splice {
            at: splice.get(0)?.as_u64()? as usize,
            removed: splice.get(1)?.as_u64()? as usize,
            added: splice.get(2)?.as_array()?.clone(),
        })
    }
}

fn follow<'a>(document: &'a mut Value, path: &[Step]) -> Result<&'a mut Value, PatchError> {
    path.iter().try_fold(document, |node, step| {
        let next = match node {
            Value::Object(object) => object.get_mut(&step.key()),
            Value::Array(list) => step.index().and_then(|index| list.get_mut(index)),
            _ => None,
        };
        next.ok_or_else(|| PatchError::MissingPath(step.key()))
    })
}

fn compare(before: &Value, after: &Value, path: &mut Vec<Step>, changes: &mut Vec<Change>) {
    match (before, after) {
        (Value::Array(before), Value::Array(after)) => compare_lists(before, after, path, changes),
        (Value::Object(before), Value::Object(after)) => {
            compare_objects(before, after, path, changes);
        }
        _ if json::equal(before, after) => {}
        _ => changes.push(Change {
            path: path.clone(),
            action: Action::Set(after.clone()),
        }),
    }
}

/// What the lists share at both ends stays. A middle of one length is compared item by item.
fn compare_lists(
    before: &[Value],
    after: &[Value],
    path: &mut Vec<Step>,
    changes: &mut Vec<Change>,
) {
    let is_same = |(a, b): &(&Value, &Value)| json::equal(a, b);
    let head = before.iter().zip(after).take_while(is_same).count();
    let (before, after) = (&before[head..], &after[head..]);
    let tail = before
        .iter()
        .rev()
        .zip(after.iter().rev())
        .take_while(is_same)
        .count();
    let before = &before[..before.len() - tail];
    let after = &after[..after.len() - tail];
    if before.len() != after.len() {
        changes.push(Change {
            path: path.clone(),
            action: Action::Splice {
                at: head,
                removed: before.len(),
                added: after.to_vec(),
            },
        });
        return;
    }
    for (index, (before, after)) in before.iter().zip(after).enumerate() {
        path.push(Step::Index(head + index));
        compare(before, after, path, changes);
        path.pop();
    }
}

fn compare_objects(
    before: &Object,
    after: &Object,
    path: &mut Vec<Step>,
    changes: &mut Vec<Change>,
) {
    compare_objects_with(before, after, path, changes, |_, _, _| false);
}

/// `compares` says whether it has compared what is at a key.
fn compare_objects_with(
    before: &Object,
    after: &Object,
    path: &mut Vec<Step>,
    changes: &mut Vec<Change>,
    mut compares: impl FnMut(&str, &mut Vec<Step>, &mut Vec<Change>) -> bool,
) {
    let step = |key: &String| Step::Key(key.clone());
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        changes.push(Change {
            path: path.iter().cloned().chain([step(key)]).collect(),
            action: Action::Delete,
        });
    }
    for (key, value) in after {
        path.push(step(key));
        match before.get(key) {
            Some(_) if compares(key, path, changes) => {}
            Some(old) => compare(old, value, path, changes),
            None => changes.push(Change {
                path: path.clone(),
                action: Action::Set(value.clone()),
            }),
        }
        path.pop();
    }
}

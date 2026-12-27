//! The revision that is being saved. `project.json` and `history.db` can't change at once, and a
//! crash between the two would leave an edit without its row in the history. The row waits in a
//! file of its own meanwhile, and opening the project adds it when the edit reached `project.json`.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uncut_compat::json;
use uncut_model::{JsonField, Op};

use crate::history::{Author, Cursor, NewRow, RowKind};
use crate::in_project::place_in_project;
use crate::projects::CACHE;
use crate::sync::sync_before_later_writes;

const PENDING_FILE: &str = "pending-revision.json";

#[derive(Clone, Debug)]
pub(crate) struct PendingRow {
    /// The newest revision of the history that the row comes after.
    pub head: Option<i64>,
    /// Of the text of `project.json` with the edit.
    project_digest: String,
    pub row: NewRow,
    pub cursor: Cursor,
}

impl PendingRow {
    pub fn new(head: Option<i64>, project_text: &str, row: &NewRow, cursor: &Cursor) -> Self {
        Self {
            head,
            project_digest: digest(project_text),
            row: row.clone(),
            cursor: cursor.clone(),
        }
    }

    /// The disk gets it before anything that is written later.
    pub fn write(&self, folder: &Path) -> io::Result<()> {
        let mut file = File::create(place_in_project(folder, file_in(folder))?)?;
        file.write_all(json::stringify(&self.to_json()).as_bytes())?;
        sync_before_later_writes(&file)
    }

    /// None as well when a crash left only a part of it.
    pub fn read(folder: &Path) -> Option<Self> {
        let text = fs::read_to_string(file_in(folder)).ok()?;
        Self::from_json(&json::parse(&text).ok()?)
    }

    pub fn remove(folder: &Path) {
        let _ = fs::remove_file(file_in(folder));
    }

    /// Whether the edit reached `project.json`, and nothing changed the text since.
    pub fn led_to(&self, project_text: &str) -> bool {
        self.project_digest == digest(project_text)
    }

    fn to_json(&self) -> Value {
        let row = &self.row;
        json!({
            "head": self.head,
            "project": self.project_digest,
            "cursor": {"past": self.cursor.past, "future": self.cursor.future},
            "row": {
                "revision": row.revision,
                "kind": row.kind.as_str(),
                "author": row.author.as_str(),
                "label": row.label,
                "at": row.at,
                "lines": row.lines,
                "turnId": row.turn_id,
                "summary": row.summary,
                "ops": row.ops.as_ref().map(JsonField::to_value),
                "undoTurn": row.undo_turn,
                "target": row.target,
            },
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let row = &value["row"];
        let text = |key: &str| row[key].as_str().map(str::to_owned);
        let ops = Some(&row["ops"]).filter(|ops| !ops.is_null());
        let ops = ops.map(|ops| Vec::<Op>::from_value(ops.clone()));
        Some(Self {
            head: value["head"].as_i64(),
            project_digest: value["project"].as_str()?.to_owned(),
            cursor: Cursor {
                past: revisions(&value["cursor"]["past"])?,
                future: revisions(&value["cursor"]["future"])?,
            },
            row: NewRow {
                revision: row["revision"].as_i64()?,
                kind: RowKind::parse(row["kind"].as_str()?)?,
                author: Author::parse(row["author"].as_str()?)?,
                label: text("label")?,
                at: text("at"),
                lines: Vec::<String>::from_value(row["lines"].clone()).ok()?,
                turn_id: text("turnId"),
                summary: text("summary"),
                ops: ops.transpose().ok()?,
                undo_turn: text("undoTurn"),
                target: row["target"].as_i64(),
            },
        })
    }
}

fn file_in(folder: &Path) -> PathBuf {
    folder.join(CACHE).join(PENDING_FILE)
}

fn revisions(list: &Value) -> Option<Vec<i64>> {
    list.as_array()?.iter().map(Value::as_i64).collect()
}

fn digest(text: &str) -> String {
    let mut hex = String::new();
    for byte in Sha256::digest(text.as_bytes()) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_comes_back_as_it_was_written() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join(CACHE)).unwrap();
        let op = json!({"op": "delete_item", "item": "a"});
        let row = NewRow {
            at: Some("2026-01-01T00:00:00.000Z".to_owned()),
            lines: vec!["Deleted a".to_owned()],
            turn_id: Some("turn-1".to_owned()),
            ops: Some(vec![Op::from_value(op).unwrap()]),
            ..NewRow::new(4, RowKind::Edit, Author::Agent, "Delete \"a\"")
        };
        let cursor = Cursor {
            past: vec![1, 3],
            future: Vec::new(),
        };
        let pending = PendingRow::new(Some(3), "{}", &row, &cursor);
        pending.write(folder.path()).unwrap();
        let read = PendingRow::read(folder.path()).unwrap();
        assert_eq!(format!("{read:?}"), format!("{pending:?}"));
        assert!(read.led_to("{}") && !read.led_to("{ }"));

        let file = file_in(folder.path());
        let text = fs::read_to_string(&file).unwrap();
        fs::write(&file, &text[..text.len() / 2]).unwrap();
        assert!(PendingRow::read(folder.path()).is_none());
        PendingRow::remove(folder.path());
        assert!(!file.exists());
    }
}

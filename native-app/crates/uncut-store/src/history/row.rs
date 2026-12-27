use rusqlite::types::{Assign, FromSql, FromSqlError, FromSqlResult, ToSql, ValueRef};
use serde_json::Value;
use uncut_core::edit::LoggedEdit;
use uncut_model::Op;

/// An enum stored as one of the texts the TypeScript app writes.
macro_rules! stored_texts {
    ($name:ident { $($variant:ident = $text:literal,)* }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($variant,)*
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }

            pub fn parse(text: &str) -> Option<Self> {
                match text {
                    $($text => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }

        impl ToSql for $name {
            fn to_sql(&self, value: Assign<'_>) -> rusqlite::Result<()> {
                self.as_str().to_sql(value)
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                Self::parse(value.as_str()?).ok_or(FromSqlError::InvalidType)
            }
        }
    };
}

stored_texts! { RowKind {
    Initial = "initial",
    Edit = "edit",
    UndoTurn = "undo-turn",
    External = "external",
    Undo = "undo",
    Redo = "redo",
    Jump = "jump",
} }

stored_texts! { Author {
    User = "user",
    Agent = "agent",
    External = "external",
    Import = "import",
} }

impl RowKind {
    /// Whether the revision only brings back the state of another one.
    pub fn is_alias(self) -> bool {
        matches!(self, Self::Undo | Self::Redo | Self::Jump)
    }
}

/// A revision without its state and its ops.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub revision: i64,
    pub at: String,
    pub kind: RowKind,
    pub author: Author,
    pub turn_id: Option<String>,
    pub summary: Option<String>,
    pub label: String,
    pub lines: Vec<String>,
    /// The revision whose state this one builds on, or brings back.
    pub parent: Option<i64>,
    /// The state and the log start here.
    pub is_boundary: bool,
    /// The turn this revision undid, or what `one_edit` says for a single edit.
    pub undo_turn: Option<String>,
    /// Patches between this state and the nearest snapshot.
    pub depth: i64,
    /// Whether the row has a patch or a snapshot of its own.
    pub is_stored: bool,
}

pub(super) const ROW_COLUMNS: &str = "revision, at, kind, author, turn_id, summary, label, lines, parent, boundary, undo_turn, depth, (patch IS NOT NULL OR snapshot IS NOT NULL) AS stored";

impl Row {
    pub(super) fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            revision: row.get("revision")?,
            at: row.get("at")?,
            kind: row.get("kind")?,
            author: row.get("author")?,
            turn_id: row.get("turn_id")?,
            summary: row.get("summary")?,
            label: row.get("label")?,
            lines: parse_lines(&row.get::<_, String>("lines")?),
            parent: row.get("parent")?,
            is_boundary: row.get::<_, i64>("boundary")? == 1,
            undo_turn: row.get("undo_turn")?,
            depth: row.get("depth")?,
            is_stored: row.get("stored")?,
        })
    }
}

const ONE_EDIT: &str = "edit:";

/// What a row that undid a single edit says in place of a turn.
pub fn one_edit(revision: i64) -> String {
    format!("{ONE_EDIT}{revision}")
}

impl Row {
    /// The revision of the edit that this row took back alone.
    pub(super) fn undone_edit(&self) -> Option<i64> {
        let undone = self.undo_turn.as_ref()?;
        undone.strip_prefix(ONE_EDIT)?.parse().ok()
    }
}

fn parse_lines(text: &str) -> Vec<String> {
    let lines: Vec<Value> = serde_json::from_str(text).unwrap_or_default();
    lines
        .iter()
        .filter_map(|line| line.as_str().map(str::to_string))
        .collect()
}

/// A revision to add.
#[derive(Clone, Debug)]
pub struct NewRow {
    pub revision: i64,
    pub kind: RowKind,
    pub author: Author,
    pub label: String,
    /// Now, when not given.
    pub at: Option<String>,
    pub lines: Vec<String>,
    pub turn_id: Option<String>,
    pub summary: Option<String>,
    pub ops: Option<Vec<Op>>,
    pub undo_turn: Option<String>,
    /// The revision an undo, a redo or a jump goes to.
    pub target: Option<i64>,
}

impl NewRow {
    pub fn new(revision: i64, kind: RowKind, author: Author, label: impl Into<String>) -> Self {
        Self {
            revision,
            kind,
            author,
            label: label.into(),
            at: None,
            lines: Vec::new(),
            turn_id: None,
            summary: None,
            ops: None,
            undo_turn: None,
            target: None,
        }
    }
}

/// The revisions undo and redo go to, the next one last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub past: Vec<i64>,
    pub future: Vec<i64>,
}

/// The edits that led to a revision, and the revision they start from.
#[derive(Clone, Debug, PartialEq)]
pub struct Log {
    pub initial: i64,
    pub edits: Vec<LoggedEdit>,
}

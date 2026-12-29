use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};

use super::problem::HistoryError;

pub const SCHEMA_VERSION: i64 = 1;

/// Each takes the tables from its place in the list to the next version. The texts stay letter for
/// letter: SQLite keeps them in the file, and the TypeScript app wrote these.
const MIGRATIONS: [&str; SCHEMA_VERSION as usize] = [
    "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
   CREATE TABLE revisions (
     revision INTEGER PRIMARY KEY,
     at TEXT NOT NULL,
     kind TEXT NOT NULL,
     author TEXT NOT NULL CHECK (author IN ('user', 'agent', 'external', 'import')),
     turn_id TEXT,
     summary TEXT,
     label TEXT NOT NULL,
     lines TEXT NOT NULL DEFAULT '[]',
     parent INTEGER,
     boundary INTEGER NOT NULL DEFAULT 0,
     undo_turn TEXT,
     depth INTEGER NOT NULL DEFAULT 0,
     ops TEXT,
     patch TEXT,
     snapshot TEXT
   );
   CREATE INDEX revisions_turn ON revisions (turn_id);
   CREATE TABLE turns (
     id TEXT PRIMARY KEY,
     ord INTEGER NOT NULL,
     prompt TEXT NOT NULL,
     status TEXT NOT NULL,
     started_at TEXT NOT NULL,
     finished_at TEXT,
     start_revision INTEGER,
     end_revision INTEGER,
     data TEXT NOT NULL
   );",
];

pub(super) fn open_file(path: &Path, patience: Duration) -> Result<Connection, HistoryError> {
    let mut db = Connection::open(path).map_err(|error| HistoryError::opening(error, path))?;
    db.busy_timeout(patience)?;
    let pages: i64 = db.query_row("PRAGMA page_count", [], |row| row.get(0))?;
    if pages == 0 {
        // Only an empty file takes this setting, which lets a compaction give pages back.
        db.execute_batch("PRAGMA auto_vacuum = INCREMENTAL")?;
    }
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL")?;
    let verdict: Option<String> = db
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .optional()?;
    if let Some(verdict) = verdict.filter(|verdict| verdict != "ok") {
        return Err(HistoryError::Damaged(verdict));
    }
    migrate(&mut db)?;
    Ok(db)
}

pub(super) fn open_in_memory() -> Connection {
    let mut db = Connection::open_in_memory().expect("SQLite opens a database in memory");
    migrate(&mut db).expect("an empty database takes the schema");
    db
}

fn migrate(db: &mut Connection) -> Result<(), HistoryError> {
    let transaction = Transaction::new(db, TransactionBehavior::Immediate)?;
    transaction
        .execute_batch("CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL)")?;
    let found: Option<i64> = transaction
        .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
        .optional()?;
    if found.is_none() {
        transaction.execute("INSERT INTO schema_version (version) VALUES (0)", [])?;
    }
    let version = found.unwrap_or(0);
    if version > SCHEMA_VERSION {
        return Err(HistoryError::Newer(version));
    }
    for migration in &MIGRATIONS[version.max(0) as usize..] {
        transaction.execute_batch(migration)?;
    }
    transaction.execute("UPDATE schema_version SET version = ?", [SCHEMA_VERSION])?;
    transaction.commit()?;
    Ok(())
}

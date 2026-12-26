use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;

const FORMAT: i64 = 1;
const PATIENCE: Duration = Duration::from_secs(5);

const TABLES: &str = "
CREATE TABLE clips (fingerprint TEXT PRIMARY KEY, indexed_at TEXT NOT NULL);
CREATE TABLE places (
  dir TEXT NOT NULL,
  media_id TEXT NOT NULL,
  fingerprint TEXT NOT NULL,
  project TEXT NOT NULL,
  path TEXT NOT NULL,
  stamp TEXT NOT NULL,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  PRIMARY KEY (dir, media_id)
);
CREATE INDEX places_fingerprint ON places (fingerprint);
CREATE TABLE projects (dir TEXT PRIMARY KEY, auto INTEGER NOT NULL);
CREATE TABLE passages (
  id INTEGER PRIMARY KEY,
  fingerprint TEXT NOT NULL,
  source TEXT NOT NULL,
  start REAL NOT NULL,
  end REAL NOT NULL,
  text TEXT NOT NULL,
  times TEXT
);
CREATE INDEX passages_clip ON passages (fingerprint, source);
CREATE VIRTUAL TABLE passages_fts USING fts5(
  text, content='passages', content_rowid='id', tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER passages_add AFTER INSERT ON passages BEGIN
  INSERT INTO passages_fts (rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER passages_remove AFTER DELETE ON passages BEGIN
  INSERT INTO passages_fts (passages_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;
";

/// Opens the index, and makes its tables when the file is new. None for one of another format.
pub(super) fn connect(file: &Path) -> rusqlite::Result<Option<Connection>> {
    let db = Connection::open(file)?;
    db.busy_timeout(PATIENCE)?;
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    match db.query_row("PRAGMA user_version", [], |row| row.get(0))? {
        FORMAT => Ok(Some(db)),
        0 => {
            db.execute_batch(&format!(
                "BEGIN IMMEDIATE; {TABLES} PRAGMA user_version = {FORMAT}; COMMIT;"
            ))?;
            Ok(Some(db))
        }
        _ => Ok(None),
    }
}

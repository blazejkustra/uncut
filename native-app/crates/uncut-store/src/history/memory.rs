use std::mem;
use std::sync::Arc;

use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::Value;
use uncut_compat::json;

use super::problem::When;
use super::{Author, History, HistoryError, RowKind, SET_META, schema};
use crate::clock::iso_now;

const COPY_ALL: &str = "BEGIN;
    INSERT INTO revisions SELECT * FROM old.revisions;
    INSERT INTO meta SELECT * FROM old.meta;
    INSERT INTO turns SELECT * FROM old.turns;
    COMMIT;";

impl History {
    /// One transaction. When the file fails, the history moves to memory and the work is done
    /// again there, so `work` must change nothing but the database.
    pub(super) fn write<T>(
        &mut self,
        work: impl Fn(&mut Self) -> Result<T, HistoryError>,
    ) -> Result<T, HistoryError> {
        match self.transaction(&work) {
            Err(error) if self.is_saved() && error.is_about_the_file() => {
                self.continue_in_memory(&error);
                self.transaction(&work)
            }
            done => done,
        }
    }

    fn transaction<T>(
        &mut self,
        work: impl Fn(&mut Self) -> Result<T, HistoryError>,
    ) -> Result<T, HistoryError> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let done = self.refuse_a_fork().and_then(|()| work(self));
        let done = done.and_then(|done| {
            self.db.execute_batch("COMMIT")?;
            Ok(done)
        });
        if done.is_err() && !self.db.is_autocommit() {
            let _ = self.db.execute_batch("ROLLBACK");
        }
        done
    }

    /// Two copies of Uncut must not write two histories into one file.
    fn refuse_a_fork(&self) -> Result<(), HistoryError> {
        if !self.is_saved() {
            return Ok(());
        }
        let on_disk = read_head(&self.db)?;
        if on_disk.as_ref() == self.meta.get("head") {
            Ok(())
        } else {
            Err(HistoryError::Forked)
        }
    }

    /// The contents of the file make no sense: a new history starts in memory.
    pub fn abandon(&mut self, error: &HistoryError) {
        let error = HistoryError::Damaged(format!("its contents can't be read: {error}"));
        self.start_in_memory(&error);
    }

    pub(super) fn start_in_memory(&mut self, error: &HistoryError) {
        self.leave_file(error, When::Opening);
        self.rows.clear();
        self.meta.clear();
        self.states.clear();
    }

    /// Keeps every revision that can still be read, or else the newest state.
    fn continue_in_memory(&mut self, error: &HistoryError) {
        self.leave_file(error, When::Writing);
        let states = mem::take(&mut self.states);
        let newest = self.head().and_then(|head| Some((head, states.get(head)?)));
        let is_forked = matches!(error, HistoryError::Forked);
        let copied = self.copy_file(is_forked).and_then(|()| self.load());
        if let Err(error) = copied {
            tracing::warn!("history.db can't be copied to memory: {error}");
            self.restart_from(newest);
        }
        self.states = states;
        let rows = &self.rows;
        self.states.keep(|revision| rows.contains_key(&revision));
    }

    fn leave_file(&mut self, error: &HistoryError, when: When) {
        self.problem = Some(error.explain(when));
        self.db = schema::open_in_memory();
    }

    fn copy_file(&mut self, is_forked: bool) -> Result<(), HistoryError> {
        self.db.busy_timeout(self.limits.patience)?;
        self.db.execute(
            "ATTACH DATABASE ? AS old",
            [self.file.to_string_lossy().as_ref()],
        )?;
        self.db.execute_batch(COPY_ALL)?;
        self.db.execute_batch("DETACH DATABASE old")?;
        if is_forked {
            self.keep_own_line()?;
        }
        Ok(())
    }

    /// Drops what the other copy of Uncut added to the file.
    fn keep_own_line(&mut self) -> Result<(), HistoryError> {
        if let Some(head) = self.head() {
            self.db
                .execute("DELETE FROM revisions WHERE revision > ?", [head])?;
        }
        for key in ["head", "past", "future"] {
            match self.meta.get(key) {
                Some(value) => self.db.execute(SET_META, [key, value])?,
                None => self.db.execute("DELETE FROM meta WHERE key = ?", [key])?,
            };
        }
        Ok(())
    }

    fn restart_from(&mut self, newest: Option<(i64, Arc<Value>)>) {
        self.db = schema::open_in_memory();
        self.rows.clear();
        self.meta.clear();
        let Some((head, state)) = newest else { return };
        let restarted = self.insert_restart(head, &state).and_then(|()| self.load());
        if let Err(error) = restarted {
            tracing::error!("the history can't restart in memory: {error}");
        }
    }

    fn insert_restart(&mut self, head: i64, state: &Value) -> Result<(), HistoryError> {
        let transaction = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute(
            "INSERT INTO revisions (revision, at, kind, author, label, boundary, snapshot) VALUES (?, ?, ?, ?, ?, 1, ?)",
            params![
                head,
                iso_now(),
                RowKind::Initial,
                Author::Import,
                "History restarted (history.db stopped saving)",
                json::stringify(state),
            ],
        )?;
        transaction.execute(SET_META, ["head", &head.to_string()])?;
        transaction.commit()?;
        Ok(())
    }
}

fn read_head(db: &Connection) -> Result<Option<String>, HistoryError> {
    let mut statement = db.prepare_cached("SELECT value FROM meta WHERE key = 'head'")?;
    let mut rows = statement.query([])?;
    Ok(match rows.next()? {
        Some(row) => Some(row.get(0)?),
        None => None,
    })
}

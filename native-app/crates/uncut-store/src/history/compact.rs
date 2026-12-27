use std::collections::HashSet;

use rusqlite::params;

use super::{History, HistoryError, Row, RowKind, State};

/// Rows over the limit before a compaction runs, so that it isn't a cost of every edit.
const SLACK: usize = 100;

/// Older revisions to drop, and the states of the kept ones that were built on them.
pub(super) struct Compaction {
    /// The oldest revision that stays.
    pub cut: i64,
    new_boundaries: Vec<(i64, State)>,
}

impl History {
    /// The plan for the rows with the added one. None while there are few enough.
    pub(super) fn plan_compaction(
        &mut self,
        added: &Row,
        added_state: &State,
    ) -> Result<Option<Compaction>, HistoryError> {
        let Some(cut) = self.oldest_to_keep(added) else {
            return Ok(None);
        };
        let new_boundaries = self
            .revisions_losing_their_start(added, cut)
            .into_iter()
            .map(|revision| {
                let state = if revision == added.revision {
                    added_state.clone()
                } else {
                    self.find_state(revision)?
                };
                Ok((revision, state))
            })
            .collect::<Result<_, HistoryError>>()?;
        Ok(Some(Compaction {
            cut,
            new_boundaries,
        }))
    }

    /// Undo, redo and jumps don't count as changes, or stepping back would push the history out.
    /// They have a limit of their own.
    fn oldest_to_keep(&self, added: &Row) -> Option<i64> {
        let limit = self.limits.rows;
        let rows = || self.rows.values().chain([added]);
        let changes: Vec<_> = rows()
            .filter(|row| !row.kind.is_alias())
            .map(|row| row.revision)
            .collect();
        let all: Vec<_> = rows().map(|row| row.revision).collect();
        let oldest_of = |revisions: &[i64], limit: usize| {
            (revisions.len() > limit + SLACK).then(|| revisions[revisions.len() - limit])
        };
        oldest_of(&changes, limit).max(oldest_of(&all, 4 * limit))
    }

    /// The kept revisions built on a dropped one, and the undone turns and edits that lose something
    /// of theirs: the log could no longer leave those out.
    fn revisions_losing_their_start(&self, added: &Row, cut: i64) -> Vec<i64> {
        let rows = || self.rows.values().chain([added]);
        let cut_turns: HashSet<_> = rows()
            .filter(|row| row.revision < cut)
            .filter_map(|row| row.turn_id.as_deref())
            .collect();
        rows()
            .filter(|row| row.revision >= cut && !row.is_boundary)
            .filter(|row| {
                let undid_cut_turn = row.kind == RowKind::UndoTurn
                    && row
                        .undo_turn
                        .as_deref()
                        .is_some_and(|turn| cut_turns.contains(turn));
                let undid_cut_edit = row.undone_edit().is_some_and(|edit| edit < cut);
                undid_cut_turn || undid_cut_edit || row.parent.is_some_and(|parent| parent < cut)
            })
            .map(|row| row.revision)
            .collect()
    }

    pub(super) fn write_compaction(&self, compaction: &Compaction) -> Result<(), HistoryError> {
        for (revision, state) in &compaction.new_boundaries {
            self.db
                .prepare_cached("UPDATE revisions SET snapshot = ?, patch = NULL, parent = NULL, boundary = 1, depth = 0 WHERE revision = ?")?
                .execute(params![state.text(), revision])?;
        }
        self.db
            .prepare_cached("DELETE FROM revisions WHERE revision < ?")?
            .execute([compaction.cut])?;
        Ok(())
    }

    /// Repeats in memory what `write_compaction` did, and gives the freed pages back to the disk.
    pub(super) fn drop_compacted(&mut self, compaction: Compaction) {
        for (revision, state) in compaction.new_boundaries {
            if let Some(row) = self.rows.get_mut(&revision) {
                row.parent = None;
                row.is_boundary = true;
                row.depth = 0;
                row.is_stored = true;
            }
            self.states.remember(revision, state);
        }
        self.rows = self.rows.split_off(&compaction.cut);
        self.states.keep(|revision| revision >= compaction.cut);
        self.rebuilt.clear();
        if self.is_saved()
            && let Err(error) = self.give_pages_back()
        {
            tracing::debug!("history.db stays larger than it needs to be: {error}");
        }
    }

    fn give_pages_back(&self) -> rusqlite::Result<()> {
        let mut vacuum = self.db.prepare("PRAGMA incremental_vacuum")?;
        let mut freed = vacuum.query([])?;
        while freed.next()?.is_some() {}
        Ok(())
    }
}

use uncut_protocol::{HistoryEntry, HistoryState, RevisionAuthor, RevisionKind};
use uncut_store::EditingSession;
use uncut_store::history::{Author, Row, RowKind};

/// Older entries are only counted.
const LISTED: usize = 200;

pub(super) fn state_of(session: &EditingSession) -> HistoryState {
    let open = session.storage();
    let (entries, total) = open.history_entries(LISTED);
    let entries = entries
        .into_iter()
        .filter_map(|entry| listed(entry.row, entry.is_current));
    HistoryState {
        dir: open.folder().display().to_string(),
        revision: shown(session.revision()),
        persistent: open.history().is_saved(),
        problem: open.history().problem().map(str::to_string),
        total,
        entries: entries.collect(),
    }
}

fn listed(row: Row, current: bool) -> Option<HistoryEntry> {
    let kind = match row.kind {
        RowKind::Initial => RevisionKind::Initial,
        RowKind::Edit => RevisionKind::Edit,
        RowKind::UndoTurn => RevisionKind::UndoTurn,
        RowKind::External => RevisionKind::External,
        RowKind::Jump => RevisionKind::Jump,
        RowKind::Undo | RowKind::Redo => return None,
    };
    let author = match row.author {
        Author::User => RevisionAuthor::User,
        Author::Agent => RevisionAuthor::Agent,
        Author::External => RevisionAuthor::External,
        Author::Import => RevisionAuthor::Import,
    };
    Some(HistoryEntry {
        revision: shown(row.revision),
        at: row.at,
        kind,
        author,
        turn_id: row.turn_id,
        label: row.label,
        lines: row.lines,
        current,
    })
}

fn shown(revision: i64) -> u64 {
    revision.try_into().unwrap_or_default()
}

/// One that no history has when it is too large.
pub(super) fn stored(revision: u64) -> i64 {
    revision.try_into().unwrap_or(i64::MAX)
}

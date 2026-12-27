mod common;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::Place;
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{Value, json};
use uncut_store::history::{
    AgentChange, AgentField, Author, Cursor, DEFAULT_AGENT_ID, HISTORY_FILE, History, Limits,
    NewRow, RowKind, TurnRecord,
};

/// Numbers that look random and are the same in every run.
struct Random(u32);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as usize % limit
    }
}

struct Session {
    history: History,
    cursor: Cursor,
    revision: i64,
    state: Arc<Value>,
}

fn quick() -> Limits {
    Limits {
        patience: Duration::from_millis(100),
        ..Limits::default()
    }
}

impl Session {
    fn open(folder: &Path) -> Self {
        let mut history = History::open_with(folder, quick());
        let Some(revision) = history.head() else {
            return Self::start(history);
        };
        Self {
            cursor: history.cursor(),
            state: history.state_at(revision).unwrap(),
            revision,
            history,
        }
    }

    fn start(mut history: History) -> Self {
        let state = Arc::new(json!({"name": "H", "items": []}));
        let row = NewRow::new(0, RowKind::Initial, Author::User, "Created");
        let cursor = history.record(&row, &state, &Cursor::default()).unwrap();
        Self {
            history,
            cursor,
            revision: 0,
            state,
        }
    }

    fn record(&mut self, row: &NewRow, state: Value, cursor: Cursor) {
        self.state = Arc::new(state);
        self.revision = row.revision;
        self.cursor = self.history.record(row, &self.state, &cursor).unwrap();
    }

    fn next(&self, kind: RowKind, author: Author) -> NewRow {
        let revision = self.revision + 1;
        NewRow::new(
            revision,
            kind,
            author,
            format!("{} {revision}", kind.as_str()),
        )
    }

    fn edit(&mut self, state: Value) {
        self.edit_by(state, Author::User, None);
    }

    fn edit_by(&mut self, state: Value, author: Author, turn: Option<&str>) {
        let row = NewRow {
            turn_id: turn.map(str::to_string),
            ops: Some(Vec::new()),
            ..self.next(RowKind::Edit, author)
        };
        let mut cursor = self.cursor.clone();
        cursor.past.push(self.revision);
        cursor.future.clear();
        self.record(&row, state, cursor);
    }

    fn rename(&mut self, name: &str) {
        self.edit(json!({"name": name, "items": self.state["items"]}));
    }

    fn undo(&mut self) {
        let mut cursor = self.cursor.clone();
        let target = cursor.past.pop().unwrap();
        cursor.future.push(self.revision);
        let row = NewRow {
            target: Some(target),
            ..self.next(RowKind::Undo, Author::User)
        };
        let state = self.history.state_at(target).unwrap();
        self.record(&row, Value::clone(&state), cursor);
    }

    fn name(&self) -> &str {
        self.state["name"].as_str().unwrap()
    }
}

fn random_change(state: &Value, random: &mut Random, turn: usize) -> Value {
    let mut state = state.clone();
    let items = state["items"].as_array_mut().unwrap();
    let place = random.below(items.len() + 1);
    match random.below(10) {
        0..=3 => items.insert(
            place,
            json!({"id": turn, "text": "x".repeat(random.below(20))}),
        ),
        4..=6 if place < items.len() => items[place]["text"] = json!(format!("Edited {turn}")),
        7..=8 if place < items.len() => {
            items.remove(place);
        }
        _ => state["name"] = json!(format!("Name {turn}")),
    }
    state
}

#[test]
fn another_database_behind_a_link_is_never_opened() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("a.uncut");
    fs::create_dir(&folder).unwrap();
    let other = root.path().join("other.db");
    let db = Connection::open(&other).unwrap();
    db.execute_batch("CREATE TABLE mine (a)").unwrap();
    drop(db);
    let before = fs::read(&other).unwrap();
    symlink(&other, folder.join(HISTORY_FILE)).unwrap();
    let session = Session::open(&folder);
    let problem = session.history.problem().unwrap();
    assert!(problem.contains("leads out of the project"), "{problem}");
    drop(session);
    assert_eq!(fs::read(&other).unwrap(), before);
}

#[test]
fn every_state_comes_back_after_closing() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = Session::open(folder.path());
    let mut random = Random(1);
    let mut states = vec![Arc::clone(&session.state)];
    for turn in 1..=120 {
        session.edit(random_change(&session.state, &mut random, turn));
        states.push(Arc::clone(&session.state));
    }
    session.undo();
    session.undo();
    let (cursor, head) = (session.cursor.clone(), session.revision);
    drop(session);

    let mut history = History::open(folder.path());
    assert!(history.is_saved());
    assert_eq!((history.head(), history.cursor()), (Some(head), cursor));
    for (revision, state) in states.iter().enumerate() {
        assert_eq!(&history.state_at(revision as i64).unwrap(), state);
    }
    assert_eq!(history.resolve(head).unwrap(), 118);
    assert_eq!(history.state_at(head).unwrap(), states[118]);
    let log = history.log_at(head).unwrap();
    assert_eq!((log.initial, log.edits.len()), (0, 118));
}

#[test]
fn the_log_leaves_undone_turns_out_and_starts_after_an_outside_change() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = Session::open(folder.path());
    session.edit_by(json!({"name": "A", "items": []}), Author::Agent, Some("T1"));
    session.rename("B");
    let undone = NewRow {
        undo_turn: Some("T1".to_string()),
        ..session.next(RowKind::UndoTurn, Author::User)
    };
    let cursor = session.cursor.clone();
    session.record(&undone, json!({"name": "C", "items": []}), cursor);
    let log = session.history.log_at(3).unwrap();
    let edits: Vec<_> = log.edits.iter().map(|edit| edit.revision).collect();
    assert_eq!(edits, [2]);

    let outside = session.next(RowKind::External, Author::External);
    session.record(
        &outside,
        json!({"name": "Git", "items": []}),
        Cursor::default(),
    );
    let log = session.history.log_at(4).unwrap();
    assert_eq!((log.initial, log.edits.len()), (4, 0));
    let boundary = session.history.boundary_of(4).unwrap();
    assert_eq!(
        (boundary.kind, boundary.parent),
        (RowKind::External, Some(3))
    );
    assert_eq!(session.history.lineage(4).len(), 5);
    assert_eq!(session.history.state_at(3).unwrap()["name"], "C");
}

#[test]
fn a_long_history_keeps_its_newest_thousand_changes() {
    let folder = tempfile::tempdir().unwrap();
    let limits = Limits {
        rows: 100,
        ..Limits::default()
    };
    let mut session = Session::start(History::open_with(folder.path(), limits));
    let mut random = Random(42);
    let mut states = Vec::new();
    for turn in 1..=450 {
        session.edit(random_change(&session.state, &mut random, turn));
        states.push((session.revision, Arc::clone(&session.state)));
    }
    assert!((100..=200).contains(&session.history.len()));
    let oldest = session.cursor.past[0];
    assert!(session.history.row(oldest).unwrap().is_boundary);
    assert!(session.history.row(oldest - 1).is_err());
    drop(session);

    let mut session = Session::open(folder.path());
    states.retain(|(revision, _)| *revision >= oldest);
    for (revision, state) in &states {
        assert_eq!(&session.history.state_at(*revision).unwrap(), state);
    }
    while !session.cursor.past.is_empty() {
        session.undo();
    }
    assert_eq!(session.history.resolve(session.revision).unwrap(), oldest);
}

#[test]
fn a_damaged_file_is_left_alone() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(HISTORY_FILE);
    let garbage = "this is not a database ".repeat(200);
    fs::write(&file, &garbage).unwrap();
    let mut session = Session::open(folder.path());
    assert!(
        session
            .history
            .problem()
            .unwrap()
            .starts_with("history.db is damaged")
    );
    session.rename("Still works");
    session.undo();
    assert_eq!(session.name(), "H");
    drop(session);
    assert_eq!(fs::read_to_string(&file).unwrap(), garbage);
}

#[test]
fn the_file_of_a_newer_uncut_is_left_alone() {
    let folder = tempfile::tempdir().unwrap();
    let db = Connection::open(folder.path().join(HISTORY_FILE)).unwrap();
    db.execute_batch("CREATE TABLE schema_version (version INTEGER NOT NULL); INSERT INTO schema_version VALUES (99);")
        .unwrap();
    let history = History::open(folder.path());
    assert_eq!(
        history.problem(),
        Some(
            "history.db was made by a newer version of Uncut (format 99; this one reads up to 1). Undo and History work until the project is closed, but aren't saved."
        )
    );
    drop(history);
    let version: i64 = db
        .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 99);
}

#[test]
fn a_locked_file_moves_the_history_to_memory_with_all_it_has() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = Session::open(folder.path());
    session.rename("One");
    let mut other = Connection::open(folder.path().join(HISTORY_FILE)).unwrap();
    let lock = other
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    let problem = "history.db is in use by another program (it's locked). Undo and History work until the project is closed, but aren't saved. Close the other program, then open the project again.";
    assert_eq!(
        History::open_with(folder.path(), quick()).problem(),
        Some(problem)
    );
    session.rename("Two");
    assert_eq!(session.history.problem(), Some(problem));
    assert_eq!(session.history.len(), 3);
    session.undo();
    session.undo();
    assert_eq!(session.name(), "H");
    drop(lock);
}

#[test]
fn a_file_that_disappears_leaves_the_newest_state() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = Session::open(folder.path());
    session.rename("One");
    session.rename("Two");
    for name in fs::read_dir(folder.path()).unwrap() {
        fs::write(name.unwrap().path(), "gone").unwrap();
    }
    session.rename("Three");
    assert!(!session.history.is_saved());
    session.undo();
    assert_eq!(session.name(), "Two");
}

#[test]
fn two_writers_do_not_mix() {
    let folder = tempfile::tempdir().unwrap();
    let mut first = Session::open(folder.path());
    first.rename("A1");
    let mut second = Session::open(folder.path());
    first.rename("A2");
    second.rename("B2");
    assert!(
        second
            .history
            .problem()
            .unwrap()
            .contains("another copy of Uncut")
    );
    assert_eq!(second.history.state_at(2).unwrap()["name"], "B2");
    assert_eq!(second.history.len(), 3);
    second.undo();
    assert_eq!(second.name(), "A1");
    first.rename("A3");
    assert!(first.history.is_saved());
    drop((first, second));
    let mut again = Session::open(folder.path());
    assert_eq!(again.name(), "A3");
    assert_eq!(again.history.state_at(2).unwrap()["name"], "A2");
}

#[test]
fn a_broken_chain_is_abandoned_and_the_project_opens() {
    let place = Place::new();
    let mut editor = place.create("Chain");
    editor.add_title("a");
    editor.add_title("b");
    drop(editor);
    let db = Connection::open(place.history("Chain")).unwrap();
    db.execute("UPDATE revisions SET patch = NULL WHERE revision = 1", [])
        .unwrap();
    drop(db);
    let editor = place.open("Chain");
    assert_eq!(
        editor.0.history().problem(),
        Some(
            "history.db is damaged (its contents can't be read: revision 1 has no stored state). Undo and History work until the project is closed, but aren't saved. Move history.db out of the project folder to start a new one."
        )
    );
    assert_eq!(editor.titles(), ["a", "b"]);
}

fn turn(id: &str, status: &str) -> TurnRecord {
    TurnRecord {
        id: id.to_string(),
        prompt: format!("do {id}"),
        status: status.to_string(),
        started_at: "2026-10-01T10:00:00.000Z".to_string(),
        finished_at: None,
        start_revision: None,
        end_revision: None,
        data: json!({"id": id, "status": status}),
    }
}

#[test]
fn turns_and_chats_come_back_for_each_agent() {
    let folder = tempfile::tempdir().unwrap();
    let mut history = History::open(folder.path());
    let mut change = AgentChange::new(DEFAULT_AGENT_ID);
    change.fields = vec![
        (AgentField::SessionId, Some("s1".to_string())),
        (AgentField::PendingNote, Some("note".to_string())),
    ];
    change.turns = vec![turn("a", "done"), turn("b", "running")];
    history.save_agent(&change).unwrap();
    change.fields = vec![(AgentField::PendingNote, Some(String::new()))];
    change.turns = vec![TurnRecord {
        start_revision: Some(3),
        ..turn("b", "done")
    }];
    change.order = Some(vec!["a".to_string(), "b".to_string()]);
    history.save_agent(&change).unwrap();
    let mut other = AgentChange::new("ag-2");
    other.turns = vec![turn("c", "done")];
    other.turn_ids = Some(vec!["c".to_string()]);
    history.save_agent(&other).unwrap();
    history.save_agent_list("[]").unwrap();
    drop(history);

    let history = History::open(folder.path());
    let main = history.agent(DEFAULT_AGENT_ID).unwrap();
    assert_eq!(main.fields.len(), 1);
    assert_eq!(main.fields[&AgentField::SessionId], "s1");
    let done = |id: &str| json!({"id": id, "status": "done"});
    assert_eq!(main.turns, [done("a"), done("b")]);
    let other = history.agent("ag-2").unwrap();
    assert_eq!(
        other.turns,
        [json!({"id": "c", "status": "done", "agentId": "ag-2"})]
    );
    assert_eq!(history.turn_agent("c").unwrap(), "ag-2");
    assert_eq!(history.turn_agent("unknown").unwrap(), DEFAULT_AGENT_ID);
    assert_eq!(history.agent_list(), Some("[]"));
}

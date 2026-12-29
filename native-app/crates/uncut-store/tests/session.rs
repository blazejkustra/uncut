mod common;

use std::sync::Arc;

use common::{Place, title};
use serde_json::{Value, json};
use uncut_store::history::{DEFAULT_AGENT_ID, RowKind};
use uncut_store::session::{AgentEdit, Edit, OwnEdits, RefusalKind, SessionError, StepRefusal};
use uncut_store::{EditingSession, Loaded};

const TURN: &str = "turn-1";

fn open(place: &Place) -> EditingSession {
    EditingSession::new(place.open("Film").0)
}

fn new_session(place: &Place) -> EditingSession {
    EditingSession::new(place.create("Film").0)
}

fn insert(id: &str, start: u32) -> Value {
    json!([{"op": "insert_item", "track": "text", "item": title(id, start)}])
}

fn change_text(id: &str, text: &str) -> Value {
    json!([{"op": "update_item", "item": id, "set": {"text": text}}])
}

fn by_agent(ops: Value) -> Edit {
    Edit {
        agent: Some(AgentEdit::new(TURN)),
        ..Edit::new(ops)
    }
}

fn texts(session: &EditingSession) -> Vec<&str> {
    let items = session.project().tracks[0].items.iter();
    items.map(|item| item.text.as_deref().unwrap()).collect()
}

fn refusal(done: Result<uncut_store::session::Snapshot, SessionError>) -> RefusalKind {
    match done {
        Err(SessionError::Refused(refusal)) => refusal.kind,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn undo_goes_on_after_a_restart() {
    let place = Place::new();
    let mut session = new_session(&place);
    session.edit(&Edit::new(insert("one", 0))).unwrap();
    session.edit(&Edit::new(insert("two", 30))).unwrap();
    session.edit(&Edit::new(change_text("one", "1"))).unwrap();
    session.undo().unwrap();
    drop(session);

    let mut session = open(&place);
    assert_eq!(session.storage().loaded(), &Loaded::Unchanged);
    assert_eq!(
        (texts(&session), session.revision()),
        (vec!["one", "two"], 4)
    );
    session.redo().unwrap();
    assert_eq!(texts(&session), ["1", "two"]);
    drop(session);

    let mut session = open(&place);
    session.undo().unwrap();
    session.undo().unwrap();
    let last = session.undo().unwrap();
    assert!(texts(&session).is_empty() && !last.can_undo && last.can_redo);
}

#[test]
fn a_turn_is_one_step_of_undo_also_after_a_restart() {
    let place = Place::new();
    let mut session = new_session(&place);
    session.edit(&Edit::new(insert("one", 0))).unwrap();
    session.edit(&by_agent(insert("two", 30))).unwrap();
    session.edit(&by_agent(change_text("two", "2"))).unwrap();
    drop(session);
    let mut session = open(&place);
    session.undo().unwrap();
    assert_eq!(texts(&session), ["one"]);
    session.redo().unwrap();
    assert_eq!(texts(&session), ["one", "2"]);
}

#[test]
fn a_turn_is_taken_out_from_under_later_edits_after_a_restart_and_put_back() {
    let place = Place::new();
    let mut session = new_session(&place);
    session.edit(&Edit::new(insert("one", 0))).unwrap();
    session.edit(&by_agent(change_text("one", "1"))).unwrap();
    session.edit(&Edit::new(insert("two", 30))).unwrap();
    drop(session);

    let mut session = open(&place);
    session.undo_turn(TURN, "Undid the turn").unwrap();
    assert_eq!(texts(&session), ["one", "two"]);
    assert_eq!(refusal(session.undo_turn(TURN, "Again")), RefusalKind::Edit);
    session.redo_turn(TURN, "Redid the turn").unwrap();
    assert_eq!(texts(&session), ["1", "two"]);
    session.undo_turn(TURN, "Undid the turn").unwrap();
    drop(session);

    let mut session = open(&place);
    assert_eq!(refusal(session.redo_turn(TURN, "Redo")), RefusalKind::Edit);
    session.undo().unwrap();
    assert_eq!(texts(&session), ["1", "two"]);
}

#[test]
fn one_edit_of_a_turn_is_taken_out_and_stays_out_after_a_restart() {
    let place = Place::new();
    let mut session = new_session(&place);
    session.edit(&Edit::new(insert("one", 0))).unwrap();
    let first = session.edit(&by_agent(change_text("one", "1"))).unwrap();
    session.edit(&by_agent(insert("two", 30))).unwrap();
    let builds_on = session.edit(&by_agent(change_text("two", "2"))).unwrap();
    let inserted = builds_on.revision - 1;
    assert_eq!(
        refusal(session.undo_edit(inserted, "Undid")),
        RefusalKind::Depends
    );
    session.undo_edit(first.revision, "Undid the text").unwrap();
    assert_eq!(texts(&session), ["one", "2"]);
    drop(session);

    let mut session = open(&place);
    assert_eq!(session.undone_edits(), [first.revision].into());
    session.undo_turn(TURN, "Undid the turn").unwrap();
    assert_eq!(texts(&session), ["one"]);
    session.undo().unwrap();
    session.undo().unwrap();
    assert_eq!(texts(&session), ["1", "2"]);
    assert!(session.undone_edits().is_empty());
}

#[test]
fn an_agent_takes_back_only_its_own_edits_one_at_a_time() {
    let place = Place::new();
    let mut session = new_session(&place);
    session.edit(&Edit::new(insert("one", 0))).unwrap();
    let two = session.edit(&by_agent(insert("two", 30))).unwrap();
    let three = session.edit(&by_agent(insert("three", 60))).unwrap();
    let mut own = OwnEdits {
        agent: DEFAULT_AGENT_ID.to_owned(),
        revisions: [two.revision, three.revision].into(),
    };
    let undone = session.undo_own(&own, TURN).unwrap();
    assert!(undone.edit.contains("three"), "{}", undone.edit);
    own.revisions.insert(undone.snapshot.revision);
    let undone = session.undo_own(&own, TURN).unwrap();
    own.revisions.insert(undone.snapshot.revision);
    assert_eq!(texts(&session), ["one"]);
    let of_user = session.undo_own(&own, TURN);
    assert!(matches!(of_user, Err(StepRefusal::OfOthers(_))));
    drop(session);

    let mut session = open(&place);
    for _ in 0..2 {
        let redone = session.redo_own(&own, TURN).unwrap();
        own.revisions.insert(redone.snapshot.revision);
    }
    assert_eq!(texts(&session), ["one", "two", "three"]);
    let more = session.redo_own(&own, TURN);
    assert!(matches!(more, Err(StepRefusal::Nothing)));
    session.undo().unwrap();
    assert_eq!(texts(&session), ["one", "two"]);
    let of_user = session.undo_own(&own, TURN);
    assert!(matches!(of_user, Err(StepRefusal::OfOthers(_))));

    let four = session.edit(&by_agent(insert("four", 90))).unwrap();
    let of_another_client = session.undo_own(&own, TURN);
    assert!(matches!(of_another_client, Err(StepRefusal::OfOthers(_))));
    own.revisions.insert(four.revision);
    session.undo_own(&own, TURN).unwrap();
    assert_eq!(texts(&session), ["one", "two"]);
}

#[test]
fn going_back_is_a_step_of_its_own() {
    let place = Place::new();
    let mut session = new_session(&place);
    session.edit(&Edit::new(insert("one", 0))).unwrap();
    session.edit(&Edit::new(insert("two", 30))).unwrap();
    session.go_back_to(1).unwrap();
    assert_eq!(texts(&session), ["one"]);
    let newest = session.storage().history().rows().next_back().unwrap();
    assert_eq!(
        (newest.kind, newest.label.as_str()),
        (
            RowKind::Jump,
            "Went back to \"Added text one on track text\""
        )
    );
    session.undo().unwrap();
    assert_eq!(texts(&session), ["one", "two"]);
    let earlier = session.project_at(1).unwrap();
    assert_eq!(earlier.tracks[0].items.len(), 1);
    assert_eq!(session.revision(), 4);
}

#[test]
fn a_dry_run_and_a_refused_edit_change_nothing() {
    let place = Place::new();
    let mut session = new_session(&place);
    session.edit(&Edit::new(insert("one", 0))).unwrap();
    let file = place.folder("Film").join("project.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let mut trial = by_agent(change_text("one", "1"));
    trial.agent.as_mut().unwrap().is_dry_run = true;
    let tried = session.edit(&trial).unwrap();
    assert_eq!(tried.project.tracks[0].items[0].text.as_deref(), Some("1"));
    let refused = session.edit(&Edit::new(change_text("nobody", "1")));
    assert_eq!(refusal(refused), RefusalKind::Edit);
    assert_eq!((texts(&session), session.revision()), (vec!["one"], 1));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
}

#[test]
fn undo_stops_at_a_change_from_outside() {
    let place = Place::new();
    let mut session = new_session(&place);
    session.edit(&Edit::new(insert("one", 0))).unwrap();
    let file = place.folder("Film").join("project.json");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("\"Film\"", "\"By hand\"")).unwrap();
    let refused = session.edit(&Edit::new(insert("two", 30)));
    assert!(matches!(refused, Err(SessionError::Project(_))));
    assert_eq!((texts(&session), session.revision()), (vec!["one"], 1));

    assert!(session.reload().unwrap());
    let now = session.snapshot();
    assert_eq!((now.revision, now.can_undo), (2, false));
    assert!(now.undo_stop.is_some());
    session.edit(&Edit::new(insert("two", 30))).unwrap();
    session.undo().unwrap();
    assert_eq!(session.project().name, "By hand");
    let stale = Edit {
        base_revision: Some(1),
        ..by_agent(insert("three", 60))
    };
    assert_eq!(refusal(session.edit(&stale)), RefusalKind::Unseen);
}

#[test]
fn undo_and_redo_share_the_items_that_stayed() {
    let place = Place::new();
    let mut session = new_session(&place);
    session.edit(&Edit::new(insert("one", 0))).unwrap();
    session.edit(&Edit::new(insert("two", 30))).unwrap();
    let before = session.project().clone();
    session.edit(&Edit::new(change_text("two", "2"))).unwrap();
    let item = |session: &EditingSession, index: usize| {
        Arc::clone(&session.project().tracks[0].items[index])
    };
    let changed = item(&session, 1);

    session.undo().unwrap();
    assert!(Arc::ptr_eq(session.project(), &before));
    session.redo().unwrap();
    assert!(Arc::ptr_eq(&item(&session, 0), &before.tracks[0].items[0]));
    assert!(Arc::ptr_eq(&item(&session, 1), &changed));
}

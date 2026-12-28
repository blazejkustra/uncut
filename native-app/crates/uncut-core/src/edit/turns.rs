//! The log of a project's edits: who changed what since, and a turn taken out or put back.

use std::collections::HashSet;
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};
use serde_json::Value;
use uncut_model::{Id, Modules, Object, Op, Project};

use super::draft::DraftTrack;
use super::loops::SharedLoops;
use super::sections::section_problem;
use super::stage::item_after;
use super::{Actor, Base, EditError, apply_after, apply_edit};
use crate::captions::with_kept_cards;
use crate::links::Links;

/// The author of what the user did.
pub const USER: &str = "user";

/// One edit that led to a revision.
#[derive(Clone, Debug, PartialEq)]
pub struct LoggedEdit {
    pub revision: i64,
    pub at: String,
    /// None: the user's.
    pub agent_id: Option<String>,
    pub ops: Vec<Op>,
    pub turn_id: Option<String>,
    pub summary: Option<String>,
}

impl LoggedEdit {
    /// The id of the agent, or `USER`.
    pub fn author(&self) -> &str {
        self.agent_id.as_deref().unwrap_or(USER)
    }

    fn actor(&self) -> Actor {
        match self.agent_id {
            Some(_) => Actor::Agent,
            None => Actor::User,
        }
    }

    fn is_of(&self, turn_id: &str) -> bool {
        self.turn_id.as_deref() == Some(turn_id)
    }
}

/// Why a turn can't be taken out or put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnError {
    /// A later edit builds on the turn.
    Depends(String),
    /// Later edits changed these, which the turn changed too.
    Conflict(Vec<String>),
    Refused(String),
}

/// What ops change, by id, and who else changed it after a revision.
pub fn conflicts(
    project: &Project,
    log: &[LoggedEdit],
    ops: &[Op],
    author: &str,
    since: i64,
) -> IndexMap<String, String> {
    let mut mine: HashSet<_> = ops.iter().flat_map(|op| touched(project, op)).collect();
    mine.extend(ops.iter().flat_map(|op| touched_beside(project, op)));
    let others = log
        .iter()
        .filter(|edit| edit.revision > since && edit.author() != author);
    let mut changed = IndexMap::new();
    for edit in others {
        let ids = edit.ops.iter().flat_map(|op| touched(project, op));
        for id in ids.filter(|id| mine.contains(id)) {
            changed.insert(id, edit.author().to_owned());
        }
    }
    changed
}

fn touched(project: &Project, op: &Op) -> Vec<String> {
    let track = |id: &str| format!("track:{id}");
    let media = |id: &str| format!("media:{id}");
    let id_of = |object: &Object| {
        let id = object.get("id").and_then(Value::as_str);
        id.unwrap_or("undefined").to_owned()
    };
    let one = match op {
        Op::NestItems(op) => {
            let main = project.main_track().map_or("undefined", |main| &main.id);
            let items = op.items.iter().chain([&op.item]).cloned();
            return items.chain([track(main)]).collect();
        }
        Op::InsertItem(op) => id_of(&op.item),
        Op::UpdateItem(op) => op.item.clone(),
        Op::TrimItem(op) => op.item.clone(),
        Op::SlipItem(op) => op.item.clone(),
        Op::RollEdit(op) => op.item.clone(),
        Op::SplitItem(op) => op.item.clone(),
        Op::MoveItem(op) => op.item.clone(),
        Op::DeleteItem(op) => op.item.clone(),
        Op::SetTransition(op) => op.item.clone(),
        Op::UnnestItem(op) => op.item.clone(),
        Op::AddTrack(op) => track(&id_of(&op.track)),
        Op::UpdateTrack(op) => track(&op.track),
        Op::DeleteTrack(op) => track(&op.track),
        Op::EditSequence(op) => format!("sequence:{}", op.sequence),
        Op::DeleteSequence(op) => format!("sequence:{}", op.sequence),
        Op::AddMedia(op) => media(&id_of(&op.media)),
        Op::UpdateMedia(op) => media(&op.media),
        Op::DeleteMedia(op) => media(&op.media),
        Op::UpdateProject(_) | Op::ResolveReviewNotes(_) => "project".to_owned(),
    };
    vec![one]
}

/// What an op changes without naming it: the items of a track it deletes, the item after a cut it
/// rolls, what is linked to the clips it nests.
fn touched_beside(project: &Project, op: &Op) -> Vec<Id> {
    match op {
        Op::DeleteTrack(op) => {
            let track = project.tracks.iter().find(|track| track.id == op.track);
            let items = track.into_iter().flat_map(|track| &track.items);
            items.map(|item| item.id.clone()).collect()
        }
        Op::RollEdit(op) => {
            let mut places = project.tracks.iter().filter_map(|track| {
                let index = track.items.iter().position(|item| item.id == op.item)?;
                Some((track, index))
            });
            let next = places
                .next()
                .and_then(|(track, index)| item_after(&DraftTrack::of(track), index).ok()?);
            next.into_iter().collect()
        }
        Op::NestItems(op) => {
            let links = Links::new(&project.tracks);
            let mates = op.items.iter().flat_map(|id| links.mates(id));
            mates.map(|mate| mate.item.id.clone()).collect()
        }
        _ => Vec::new(),
    }
}

/// The project without a turn, and the edits that stay: `log` made again from the project it starts
/// from.
pub fn undo_turn(
    initial: &Arc<Project>,
    current: &Arc<Project>,
    log: &[LoggedEdit],
    turn_id: &str,
    modules: &Modules,
) -> Result<(Arc<Project>, Vec<LoggedEdit>), TurnError> {
    if !log.iter().any(|edit| edit.is_of(turn_id)) {
        let message = format!("Turn \"{turn_id}\" has no edits in this session");
        return Err(TurnError::Refused(message));
    }
    let is_out = |edit: &LoggedEdit| edit.is_of(turn_id);
    without(initial, current, log, is_out, "this turn", modules)
}

/// The project without the edit that led to a revision, and the edits that stay.
pub fn undo_edit(
    initial: &Arc<Project>,
    current: &Arc<Project>,
    log: &[LoggedEdit],
    revision: i64,
    modules: &Modules,
) -> Result<(Arc<Project>, Vec<LoggedEdit>), TurnError> {
    if !log.iter().any(|edit| edit.revision == revision) {
        let message = "The edit isn't in the project's history any more";
        return Err(TurnError::Refused(message.to_owned()));
    }
    let is_out = |edit: &LoggedEdit| edit.revision == revision;
    without(initial, current, log, is_out, "this edit", modules)
}

fn without(
    initial: &Arc<Project>,
    current: &Arc<Project>,
    log: &[LoggedEdit],
    is_out: impl Fn(&LoggedEdit) -> bool,
    what: &str,
    modules: &Modules,
) -> Result<(Arc<Project>, Vec<LoggedEdit>), TurnError> {
    let kept = log.iter().filter(|edit| !is_out(edit));
    let mut project = Arc::clone(initial);
    let mut loops = SharedLoops::default();
    for edit in kept.clone() {
        let base = Base::Project(&project);
        let applied = apply_after(&mut loops, base, &edit.ops, edit.actor(), modules);
        project = applied.map_err(|error| TurnError::Depends(dependency(edit, what, &error)))?;
    }
    let project = with_kept_cards(current, project);
    let project = project.map_err(|error| TurnError::Refused(error.message))?;
    let changed = section_problem(current, &project, Actor::User);
    let changed = changed.map_err(|error| TurnError::Refused(error.message))?;
    if changed.is_some() {
        let message = format!("Undoing {what} would change a locked section");
        return Err(TurnError::Refused(message));
    }
    Ok((project, kept.cloned().collect()))
}

fn dependency(edit: &LoggedEdit, what: &str, error: &EditError) -> String {
    let summary = edit.summary.as_deref().filter(|text| !text.is_empty());
    let summary = summary.map_or_else(String::new, |text| format!(" (\"{text}\")"));
    format!("A later edit builds on {what}{summary}: {}", error.message)
}

/// The one edit by the user that puts back a turn which was undone at a revision.
pub fn redo_turn(
    project: &Arc<Project>,
    log: &[LoggedEdit],
    turn: &[LoggedEdit],
    undone_at: i64,
    modules: &Modules,
) -> Result<RedoneTurn, TurnError> {
    let Some(first) = turn.first() else {
        let message = "The turn has no edits to redo";
        return Err(TurnError::Refused(message.to_owned()));
    };
    if log.iter().any(|edit| edit.turn_id == first.turn_id) {
        let message = "The turn's edits are in the project already";
        return Err(TurnError::Refused(message.to_owned()));
    }
    let touched_by = |edit: &LoggedEdit| -> Vec<_> {
        let ids = edit.ops.iter().flat_map(|op| touched(project, op));
        ids.collect()
    };
    let mine: HashSet<_> = turn.iter().flat_map(touched_by).collect();
    let later = log.iter().filter(|edit| edit.revision > undone_at);
    let clash: IndexSet<_> = later
        .flat_map(touched_by)
        .filter(|id| mine.contains(id))
        .collect();
    if !clash.is_empty() {
        return Err(TurnError::Conflict(clash.into_iter().collect()));
    }
    let ops: Vec<_> = turn.iter().flat_map(|edit| edit.ops.clone()).collect();
    let project = apply_edit(Base::Project(project), &ops, Actor::User, modules);
    let project = project.map_err(|error| TurnError::Refused(error.message))?;
    let what = first.summary.as_deref().unwrap_or("the turn's edits");
    let summary = match turn.len() - 1 {
        0 => format!("Redo: {what}"),
        more => format!("Redo: {what} and {more} more"),
    };
    Ok(RedoneTurn {
        project,
        ops,
        summary,
    })
}

#[derive(Clone, Debug)]
pub struct RedoneTurn {
    pub project: Arc<Project>,
    pub ops: Vec<Op>,
    pub summary: String,
}

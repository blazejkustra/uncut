//! Edits: a list of ops, made as one, or refused with the texts the TypeScript app has.

mod cut;
mod cut_keys;
mod draft;
mod inert;
mod locks;
mod loops;
mod nest;
mod notes;
mod ops;
mod part;
mod section_plans;
mod sections;
mod shorter;
mod slice;
mod stage;
mod trail;
mod turns;

use std::sync::Arc;

use serde_json::Value;
use uncut_compat::text::{trim, utf16_len};
use uncut_model::{JsonField, Modules, Op, Problem, Project, validate_change, validate_project};

pub use cut::graphic_frame;
pub(crate) use cut::{speed_keys_within, whole_source_frames};
pub(crate) use cut_keys::keys_without;
pub use inert::{ignored_places, inert_field_problem};
pub(crate) use ops::uses_media;
pub(crate) use part::part_of;
pub use section_plans::{SectionPlan, lock_around, lock_rest, mark_section, remove_section};
pub(crate) use sections::section_problem;
pub(crate) use shorter::{box_keys_to, ended_at, fields_ending_at, gain_keys_to, scaled_key};
pub(crate) use slice::try_slice;
pub use slice::{FrameRange, slice_project};
pub use turns::{
    LoggedEdit, RedoneTurn, TurnError, USER, conflicts, redo_turn, undo_edit, undo_turn,
};

use draft::{Draft, Halt};
use loops::SharedLoops;
use notes::with_following_notes;

use crate::captions::{with_covering_captions, with_kept_cards};

const MAX_NAME_LENGTH: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Actor {
    User,
    /// Held to everything the user locked, and never the one to unlock it.
    Agent,
}

/// What an edit starts from.
#[derive(Clone, Copy, Debug)]
pub enum Base<'a> {
    /// A project that fits the schema, as an opened or edited one does.
    Project(&'a Arc<Project>),
    /// Any JSON, from `uncut_compat::json::parse`.
    Unchecked(&'a Value),
}

/// Why an edit changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditError {
    pub message: String,
    pub problems: Vec<Problem>,
}

impl EditError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self::with(message, Vec::new())
    }

    fn with(message: impl Into<String>, problems: Vec<Problem>) -> Self {
        Self {
            message: message.into(),
            problems,
        }
    }

    /// The first thing wrong.
    pub(crate) fn into_first_message(self) -> String {
        let first = self.problems.into_iter().next();
        first.map_or(self.message, |problem| problem.message)
    }
}

/// The project with every op applied, in order. The ops must have passed `validate_ops`.
pub fn apply_edit(
    base: Base,
    ops: &[Op],
    actor: Actor,
    modules: &Modules,
) -> Result<Arc<Project>, EditError> {
    apply_after(&mut SharedLoops::default(), base, ops, actor, modules)
}

/// `apply_edit` for one of several edits made in a row, whose splits `loops` remembers.
fn apply_after(
    loops: &mut SharedLoops,
    base: Base,
    ops: &[Op],
    actor: Actor,
    modules: &Modules,
) -> Result<Arc<Project>, EditError> {
    let mut draft = match base {
        Base::Project(project) => Draft::of(project),
        Base::Unchecked(value) => Draft::read(value),
    };
    draft.loops = std::mem::take(loops);
    let applied = draft.apply_all(ops);
    *loops = draft.loops.clone();
    match applied {
        Err(Halt::Refused(error)) => return Err(error),
        Err(Halt::Unread) => return Err(invalid(validate_project(&draft.to_value(), modules))),
        Ok(()) => {}
    }
    let after = match (draft.finish(), base) {
        (Ok(after), Base::Project(before)) => following(before, after),
        (Ok(after), Base::Unchecked(_)) => Arc::new(after),
        (Err(value), _) => return Err(invalid(validate_project(&value, modules))),
    };
    let (after, problems) = match base {
        Base::Project(before) => {
            check_locks(before, &after, actor)?;
            let after = with_kept_cards(before, after)?;
            let problems = validate_change(before, &after, modules);
            (after, problems)
        }
        Base::Unchecked(value) => {
            if let Ok(before) = Project::from_value(value.clone()) {
                check_locks(&Arc::new(before), &after, actor)?;
            }
            let problems = validate_project(&after.to_value(), modules);
            (after, problems)
        }
    };
    if problems.is_empty() {
        Ok(after)
    } else {
        Err(invalid(problems))
    }
}

/// The project after ops of the user, which nothing has validated.
pub(crate) fn apply_unchecked(
    before: &Arc<Project>,
    ops: &[Op],
) -> Result<Arc<Project>, EditError> {
    apply_unchecked_by(Actor::User, before, ops)
}

/// The project after ops which nothing has validated. Locks hold for an agent.
pub(crate) fn apply_unchecked_by(
    actor: Actor,
    before: &Arc<Project>,
    ops: &[Op],
) -> Result<Arc<Project>, EditError> {
    let mut draft = Draft::of(before);
    draft.apply_all(ops).map_err(|halt| match halt {
        Halt::Refused(error) => error,
        Halt::Unread => unreadable(),
    })?;
    let after = draft.finish().map_err(|_| unreadable())?;
    let after = following(before, after);
    check_locks(before, &after, actor)?;
    with_kept_cards(before, after)
}

/// The project with what the app itself keeps in place after an edit.
fn following(before: &Arc<Project>, after: Project) -> Arc<Project> {
    let after = Arc::new(with_covering_captions(before, after));
    with_following_notes(before, after)
}

fn unreadable() -> EditError {
    EditError::new("The edit would make the project invalid")
}

fn invalid(problems: Vec<Problem>) -> EditError {
    EditError::with("The edit would make the project invalid", problems)
}

fn check_locks(before: &Arc<Project>, after: &Arc<Project>, actor: Actor) -> Result<(), EditError> {
    if let Some(problem) = section_problem(before, after, actor)? {
        let message = "The edit would change a locked section";
        return Err(EditError::with(message, vec![problem]));
    }
    let locked = match actor {
        Actor::Agent => locks::lock_problem(before, after)?,
        Actor::User => None,
    };
    locked.map_or(Ok(()), |problem| {
        let message = "The edit would change something the user locked";
        Err(EditError::with(message, vec![problem]))
    })
}

/// What is wrong with a project's name that an edit gives it.
pub fn name_problem(name: &str) -> Option<Problem> {
    let message = if trim(name).is_empty() {
        "A project needs a name.".to_string()
    } else if utf16_len(name) > MAX_NAME_LENGTH {
        format!("A project name can be at most {MAX_NAME_LENGTH} characters.")
    } else {
        return None;
    };
    Some(Problem::new("name", "/name", message))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;

    const MODULES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../spec/modules/builtin");

    fn film() -> Arc<Project> {
        let project = json!({
            "format": "uncut/0", "name": "Film", "media": [],
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "tracks": [
                { "id": "titles", "kind": "text", "name": "Titles", "items": [
                    { "id": "title", "type": "text", "text": "Hi", "start": 10, "duration": 20 },
                    { "id": "late", "type": "text", "text": "End", "start": 60, "duration": 20 },
                ] },
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                    { "id": "first", "type": "text", "text": "One", "duration": 50 },
                    { "id": "second", "type": "text", "text": "Two", "duration": 50, "locked": true },
                ] },
            ],
            "sections": [{ "id": "kept", "start": 0, "end": 50, "state": "locked" }],
        });
        Arc::new(Project::from_value(project).unwrap())
    }

    fn edited(project: &Arc<Project>, op: Value, actor: Actor) -> Result<Arc<Project>, EditError> {
        let modules = Modules::load(Path::new(MODULES)).unwrap();
        let ops = [Op::from_value(op).unwrap()];
        apply_edit(Base::Project(project), &ops, actor, &modules)
    }

    #[test]
    fn an_edit_copies_only_what_it_changes() {
        let before = film();
        let op = json!({ "op": "trim_item", "item": "late", "edge": "end", "frames": 5 });
        let after = edited(&before, op, Actor::User).unwrap();
        let is_shared = |track: usize, item: usize| {
            let items = |project: &Arc<Project>| Arc::clone(&project.tracks[track].items[item]);
            Arc::ptr_eq(&items(&before), &items(&after))
        };
        assert!(Arc::ptr_eq(&before.tracks[1], &after.tracks[1]));
        assert!(is_shared(0, 0) && !is_shared(0, 1));
    }

    #[test]
    fn an_index_counts_on_the_main_track_only() {
        let title =
            json!({ "id": "new", "type": "text", "text": "New", "start": 90, "duration": 9 });
        let op = json!({ "op": "insert_item", "track": "titles", "index": 0, "item": title });
        let after = edited(&film(), op, Actor::User).unwrap();
        assert_eq!(after.tracks[0].items.last().unwrap().id, "new");
    }

    #[test]
    fn a_refused_edit_says_what_holds_it() {
        let before = film();
        let trim = json!({ "op": "trim_item", "item": "first", "edge": "end", "frames": 5 });
        let refused = edited(&before, trim, Actor::User).unwrap_err();
        assert_eq!(refused.message, "The edit would change a locked section");
        assert_eq!(refused.problems[0].path, "/sections/kept");
        let delete = json!({ "op": "delete_item", "item": "second" });
        assert!(edited(&before, delete, Actor::Agent).is_err());
    }
}

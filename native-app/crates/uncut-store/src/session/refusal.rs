use indexmap::IndexMap;
use uncut_core::edit::{EditError, TurnError};
use uncut_model::Problem;

use super::authors::Authors;
use crate::ProjectError;

/// Which check an edit didn't pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefusalKind {
    Malformed,
    BaseRevision,
    /// Something that isn't an edit changed the project since its author read it.
    Unseen,
    /// The type of the item ignores the field.
    Inert,
    /// A linked item can't follow.
    Linked,
    /// Someone else changed the same thing since.
    Conflict,
    Edit,
    Name,
    /// The project it leads to isn't valid.
    Invalid,
    /// A later edit builds on the turn to undo.
    Depends,
}

impl RefusalKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::BaseRevision => "base-revision",
            Self::Unseen => "unseen",
            Self::Inert => "inert",
            Self::Linked => "linked",
            Self::Conflict => "conflict",
            Self::Edit => "edit",
            Self::Name => "name",
            Self::Invalid => "invalid",
            Self::Depends => "depends",
        }
    }
}

/// Why an edit changed nothing, in the words of the TypeScript app.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct EditRefusal {
    pub kind: RefusalKind,
    pub message: String,
    pub problems: Vec<Problem>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SessionError {
    #[error(transparent)]
    Refused(#[from] EditRefusal),
    #[error(transparent)]
    Project(#[from] ProjectError),
}

impl EditRefusal {
    pub(super) fn new(
        kind: RefusalKind,
        message: impl Into<String>,
        problems: Vec<Problem>,
    ) -> Self {
        Self {
            kind,
            message: message.into(),
            problems,
        }
    }

    pub(super) fn of_problem(kind: RefusalKind, problem: Problem) -> Self {
        Self::new(kind, problem.message.clone(), vec![problem])
    }

    fn of_text(kind: RefusalKind, message: String) -> Self {
        Self::of_problem(kind, Problem::new(kind.as_str(), "/", message))
    }

    /// An edit on a revision the project hasn't reached.
    pub fn of_future_base(base: i64, revision: i64) -> Self {
        let message =
            format!("baseRevision {base} is newer than the project (revision {revision})");
        let problem = Problem::new(
            "base-revision",
            "/baseRevision",
            "a revision from the future",
        );
        Self::new(RefusalKind::BaseRevision, message, vec![problem])
    }

    pub(super) fn of_edit(error: EditError) -> Self {
        Self::new(RefusalKind::Edit, error.message, error.problems)
    }

    pub(super) fn of_link(message: String) -> Self {
        Self::of_problem(RefusalKind::Linked, Problem::new("linked", "/ops", message))
    }

    pub(super) fn of_users_conflict(changed: &IndexMap<String, String>) -> Self {
        let problem = |id| {
            Problem::new(
                "conflict",
                id,
                format!("\"{id}\" was changed by a newer edit"),
            )
        };
        let message = newer_edits_to(changed.keys());
        let problems = changed.keys().map(problem).collect();
        Self::new(RefusalKind::Conflict, message, problems)
    }

    pub(super) fn of_agents_conflict(
        changed: &IndexMap<String, String>,
        authors: &Authors,
    ) -> Self {
        let mut by_author: IndexMap<&str, Vec<&str>> = IndexMap::new();
        for (id, author) in changed {
            by_author.entry(author).or_default().push(id);
        }
        let said: Vec<_> = by_author
            .iter()
            .map(|(author, ids)| {
                let author = authors.words(author);
                format!("{} (changed by {author})", ids.join(", "))
            })
            .collect();
        let message = format!(
            "Conflicts with newer edits to: {}. Read the project again and keep their changes.",
            said.join("; ")
        );
        let problem = |(id, author): (&String, &String)| {
            let author = authors.words(author);
            let message = format!("\"{id}\" was changed by {author} after your baseRevision");
            Problem::new("conflict", id, message)
        };
        Self::new(
            RefusalKind::Conflict,
            message,
            changed.iter().map(problem).collect(),
        )
    }

    pub(super) fn of_undone_turn(error: TurnError) -> Self {
        match error {
            TurnError::Depends(message) => Self::of_text(RefusalKind::Depends, message),
            other => Self::of_redone_turn(other),
        }
    }

    pub(super) fn of_redone_turn(error: TurnError) -> Self {
        match error {
            TurnError::Depends(message) | TurnError::Refused(message) => {
                Self::of_text(RefusalKind::Edit, message)
            }
            TurnError::Conflict(ids) => {
                let message = format!(
                    "A later edit changed what the turn changed ({}): undo that first",
                    ids.join(", ")
                );
                let problem = Problem::new("conflict", "/", newer_edits_to(ids.iter()));
                Self::new(RefusalKind::Conflict, message, vec![problem])
            }
        }
    }
}

fn newer_edits_to<'a>(ids: impl Iterator<Item = &'a String>) -> String {
    let ids: Vec<_> = ids.map(String::as_str).collect();
    format!("Conflicts with newer edits to: {}", ids.join(", "))
}

use std::collections::HashSet;

use indexmap::IndexMap;
use uncut_core::edit::LoggedEdit;

use super::authors::Authors;
use crate::Loaded;

/// A change that isn't an edit of the log: the project was opened, reloaded, or taken back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnloggedChange {
    pub revision: i64,
    /// What happened, as the only agent of a project reads it.
    pub what: String,
    /// The net changes an agent is told already show it.
    pub is_quiet: bool,
    /// The project was opened again and is as it was.
    pub is_unchanged: bool,
    /// Of an undo or a redo that reached edits of agents.
    pub step: Option<StepNote>,
}

/// Whose edits an undo took back, or a redo brought back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepNote {
    did: &'static str,
    verb: &'static str,
    /// The agent and the name of each edit.
    edits: Vec<(String, String)>,
}

impl UnloggedChange {
    pub(super) fn new(revision: i64, what: impl Into<String>) -> Self {
        Self {
            revision,
            what: what.into(),
            is_quiet: false,
            is_unchanged: false,
            step: None,
        }
    }

    pub(super) fn loaded(revision: i64, loaded: &Loaded) -> Self {
        Self {
            is_unchanged: *loaded == Loaded::Unchanged,
            ..Self::new(revision, loaded.to_string())
        }
    }

    /// An undo or a redo between two logs, of which the longer one has the edits it reached.
    pub(super) fn of_step(
        revision: i64,
        is_undo: bool,
        longer: &[LoggedEdit],
        shorter: &[LoggedEdit],
    ) -> Self {
        let (did, verb) = if is_undo {
            ("Used undo (⌘Z)", "took back")
        } else {
            ("Used redo (⇧⌘Z)", "brought back")
        };
        let kept: HashSet<_> = shorter.iter().map(|edit| edit.revision).collect();
        let reached = longer.iter().filter(|edit| !kept.contains(&edit.revision));
        let edits: Vec<_> = reached
            .filter_map(|edit| Some((edit.agent_id.clone()?, name_of(edit))))
            .collect();
        if edits.is_empty() {
            return Self {
                is_quiet: true,
                ..Self::new(revision, did)
            };
        }
        let names: Vec<_> = edits.iter().map(|(_, name)| name.as_str()).collect();
        let what = format!("{did}, which {verb} your {}", edits_words(&names));
        Self {
            step: Some(StepNote { did, verb, edits }),
            ..Self::new(revision, what)
        }
    }

    pub(super) fn words_for(&self, reader: &str, authors: &Authors) -> String {
        let Some(StepNote { did, verb, edits }) = &self.step else {
            return self.what.clone();
        };
        let mut by_agent: IndexMap<&str, Vec<&str>> = IndexMap::new();
        for (agent, name) in edits {
            by_agent.entry(agent).or_default().push(name);
        }
        let own = by_agent.shift_remove(reader);
        let own = own.map(|names| format!("your {}", edits_words(&names)));
        let others = by_agent.iter().map(|(agent, names)| {
            let agent = possessive(authors.words(agent));
            format!("{agent} {}", edits_words(names))
        });
        let parts: Vec<_> = own.into_iter().chain(others).collect();
        format!("{did}, which {verb} {}", parts.join(" and "))
    }
}

fn name_of(edit: &LoggedEdit) -> String {
    match edit.summary.as_deref().filter(|text| !text.is_empty()) {
        Some(summary) => format!("\"{summary}\""),
        None => format!("revision {}", edit.revision),
    }
}

fn edits_words(names: &[&str]) -> String {
    let plural = if names.len() == 1 { "" } else { "s" };
    format!("edit{plural} {}", names.join(", "))
}

fn possessive(name: &str) -> String {
    if name.ends_with('s') {
        format!("{name}'")
    } else {
        format!("{name}'s")
    }
}

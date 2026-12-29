//! What an agent is told of changes that others made since it last looked.

mod net;

use std::sync::Arc;

use uncut_core::edit::LoggedEdit;
use uncut_core::words::describe_op;
use uncut_core::{Actor, Base, apply_edit};
use uncut_model::{Modules, Project};
use uncut_store::EditingSession;

use net::Change;

/// At most this many edits are listed in a message.
const MOST_LINES: usize = 30;

const KEPT: &str = "They are intentional. Keep them, build on them, and don't undo them unless the user asks. If one looks like a mistake, ask about it once; after that leave it and don't ask again.";
const IN_BRIEF: &str = "That was too much to list in full, so only their ids are named: project_read shows them as they are now. Read it before editing them.";

/// The agent a note is for, and the names of the others by their ids.
#[derive(Clone, Debug)]
pub struct Reader {
    pub agent_id: String,
    pub names: Vec<(String, String)>,
}

impl Reader {
    fn is_own(&self, edit: &LoggedEdit) -> bool {
        edit.agent_id.as_ref() == Some(&self.agent_id)
    }

    /// None for the user's edits and its own.
    fn other<'a>(&'a self, edit: &LoggedEdit) -> Option<&'a str> {
        let id = edit.agent_id.as_ref().filter(|id| **id != self.agent_id)?;
        let named = self.names.iter().find(|(known, _)| known == id);
        Some(named.map_or("another agent", |(_, name)| name))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Note {
    /// Empty when nothing happened.
    pub text: String,
    /// It leaves nothing out: an agent that got it knows the project as it is now.
    pub shows_all: bool,
}

/// The net changes since a revision. Earlier openings are left out: the note that was kept with the
/// chat has them.
pub fn note_since(session: &mut EditingSession, since: i64, reader: &Reader) -> Note {
    let from = since.max(session.opened_at());
    let before = session.project_at(from).ok();
    let base = match &before {
        Some(before) => others_edits(before, session, from, reader),
        None => logged_edits(session, from, reader),
    };
    let happened: Vec<_> = session
        .unlogged()
        .iter()
        .filter(|change| change.revision > since)
        .collect();
    let loud = happened.iter().filter(|change| !change.is_quiet);
    let extra: Vec<_> = loud
        .map(|change| format!("- {}", session.words_for(change, &reader.agent_id)))
        .collect();
    let nothing_left = cancelled_out(session.revision());
    let shows_all = before.is_some()
        && !base.contains(IN_BRIEF)
        && !happened
            .iter()
            .any(|change| !change.is_quiet && !change.is_unchanged);
    let text = if extra.is_empty() {
        if base.is_empty() && !happened.is_empty() {
            nothing_left
        } else {
            base
        }
    } else if base.is_empty() || base == nothing_left {
        let revision = session.revision();
        let first = format!(
            "Since your last turn the user changed the project (now at revision {revision}). Read it again before editing; keep what they did."
        );
        format!("{first}\n{}", extra.join("\n"))
    } else {
        format!("{base}\n{}", extra.join("\n"))
    };
    Note { text, shows_all }
}

/// The note kept from an earlier opening, then the current one unless the first ends with it.
pub fn join(kept: &str, current: &str) -> String {
    match (
        kept.is_empty(),
        current.is_empty() || kept.ends_with(current),
    ) {
        (true, _) => current.to_string(),
        (false, true) => format!("Earlier, before the project was closed and reopened:\n{kept}"),
        (false, false) => {
            format!("Earlier, before the project was closed and reopened:\n{kept}\n\n{current}")
        }
    }
}

/// The note with at most `MOST_LINES` edits, the rest counted.
pub fn shortened(note: &str) -> String {
    let (mut listed, mut dropped, mut is_kept) = (0, 0, true);
    let is_shown = |line: &&str| {
        if line.starts_with("  - ") {
            return is_kept;
        }
        if !line.starts_with("- ") {
            return true;
        }
        is_kept = listed < MOST_LINES;
        *(if is_kept { &mut listed } else { &mut dropped }) += 1;
        is_kept
    };
    let mut lines: Vec<_> = note
        .split('\n')
        .filter(is_shown)
        .map(str::to_string)
        .collect();
    if dropped > 0 {
        let plural = if dropped == 1 { "" } else { "s" };
        lines.push(format!(
            "- and {dropped} more edit{plural} (project_read shows the project as it is now)"
        ));
    }
    lines.join("\n")
}

fn cancelled_out(revision: i64) -> String {
    format!(
        "The project is at revision {revision} now. The user's changes since your last turn cancel out (the project is as you left it), but read it again before editing."
    )
}

fn things(count: usize) -> String {
    format!("{count} thing{}", if count == 1 { "" } else { "s" })
}

/// The project as the reader knows it: with every edit that isn't reported made again on it. An
/// edit that no longer fits, because it built on a reported one, is left out.
fn known_project(
    before: &Arc<Project>,
    log: &[LoggedEdit],
    since: i64,
    modules: &Modules,
    is_reported: impl Fn(&LoggedEdit) -> bool,
) -> Arc<Project> {
    let mut project = Arc::clone(before);
    for edit in log
        .iter()
        .filter(|edit| edit.revision > since && !is_reported(edit))
    {
        let actor = if edit.agent_id.is_some() {
            Actor::Agent
        } else {
            Actor::User
        };
        if let Ok(after) = apply_edit(Base::Project(&project), &edit.ops, actor, modules) {
            project = after;
        }
    }
    project
}

fn others_edits(
    before: &Arc<Project>,
    session: &EditingSession,
    since: i64,
    reader: &Reader,
) -> String {
    let log = session.log();
    let modules = session.storage().modules();
    let newer = || {
        log.iter()
            .filter(|edit| edit.revision > since && !reader.is_own(edit))
    };
    let changes = |is_reported: &dyn Fn(&LoggedEdit) -> bool| -> Vec<Change> {
        let known = known_project(before, log, since, modules, is_reported);
        let reported = newer()
            .filter(|edit| is_reported(edit))
            .map(|edit| edit.ops.as_slice());
        let discarded = net::discarded(session.project(), reported);
        net::between(&known, session.project(), &discarded)
    };
    let names = net::in_order_of_appearance(newer().filter_map(|edit| reader.other(edit)));
    let revision = session.revision();
    if names.is_empty() {
        if newer().next().is_none() {
            return String::new();
        }
        return edits_by_hand(&changes(&|edit| !reader.is_own(edit)), revision);
    }
    let by_user = changes(&|edit| edit.agent_id.is_none());
    let by_agent: Vec<_> = names
        .iter()
        .map(|name| (name, changes(&|edit| reader.other(edit) == Some(name))))
        .collect();
    let all: Vec<_> = by_user
        .iter()
        .chain(by_agent.iter().flat_map(|(_, changes)| changes))
        .cloned()
        .collect();
    if all.is_empty() {
        return cancelled_out(revision);
    }
    let in_full = net::fits_in_full(&all);
    let mut lines = vec![format!(
        "The project changed since your last turn (now at revision {revision}). This is the net result: anything done and then undone or reverted isn't listed."
    )];
    if !by_user.is_empty() {
        lines.push(format!(
            "The user changed {} by hand. {KEPT}",
            things(by_user.len())
        ));
        lines.extend(
            net::listed(&by_user, in_full)
                .iter()
                .map(|line| format!("- {line}")),
        );
    }
    let of_agents = all.len() - by_user.len();
    if of_agents > 0 {
        lines.push(format!(
            "Other agents in this project changed {}. Build on their edits; don't redo or revert them (if you disagree, tell the user).",
            things(of_agents)
        ));
        for (name, changes) in &by_agent {
            let listed = net::listed(changes, in_full);
            lines.extend(listed.iter().map(|line| format!("- by {name}: {line}")));
        }
    }
    if !in_full {
        lines.push(IN_BRIEF.to_string());
    }
    lines.join("\n")
}

fn edits_by_hand(changes: &[Change], revision: i64) -> String {
    if changes.is_empty() {
        return cancelled_out(revision);
    }
    let in_full = net::fits_in_full(changes);
    let mut lines = vec![
        format!(
            "The user changed {} by hand since your last turn (now at revision {revision}). This is the net result: anything they did and then undid or reverted isn't listed.",
            things(changes.len())
        ),
        KEPT.to_string(),
    ];
    lines.extend(
        net::listed(changes, in_full)
            .iter()
            .map(|line| format!("- {line}")),
    );
    if !in_full {
        lines.push(IN_BRIEF.to_string());
    }
    lines.join("\n")
}

/// Every edit as the log has it, for when the history no longer has the project at `since`.
fn logged_edits(session: &EditingSession, since: i64, reader: &Reader) -> String {
    let newer = || {
        let log = session.log().iter();
        log.filter(|edit| edit.revision > since && !reader.is_own(edit))
    };
    let lines: Vec<_> = newer()
        .flat_map(|edit| {
            let by = reader
                .other(edit)
                .map(|name| format!("by {name}: "))
                .unwrap_or_default();
            edit.ops.iter().map(move |op| {
                let words = describe_op(op, session.project(), edit.summary.as_deref());
                format!("- {by}{words}")
            })
        })
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let count = format!(
        "{} edit{}",
        lines.len(),
        if lines.len() == 1 { "" } else { "s" }
    );
    let revision = session.revision();
    let (first, second) = if newer().any(|edit| reader.other(edit).is_some()) {
        (
            format!(
                "The user and other agents made {count} since your last turn (now at revision {revision})."
            ),
            "Keep them and build on them: the user's are intentional; don't redo or revert another agent's (if you disagree, tell the user).",
        )
    } else {
        (
            format!(
                "The user made {count} by hand since your last turn (now at revision {revision})."
            ),
            KEPT,
        )
    };
    format!("{first}\n{second}\n{}", lines.join("\n"))
}

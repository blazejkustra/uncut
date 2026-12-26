use serde_json::{Value, json};
use uncut_store::EditingSession;
use uncut_store::session::{AgentEdit, Edit, SessionError};

use crate::{Answer, optional_text, text};

/// What the editing session makes of a step: the revision it leads to, or the refusal.
pub fn answer(session: &mut EditingSession, step: &Value) -> Answer {
    let turn = (text(step, "turnId"), text(step, "label"));
    let done = match text(step, "do") {
        "edit" => session.edit(&edit(step)),
        "convertLinks" => session.convert_links(),
        "undo" => session.undo().map_err(SessionError::from),
        "redo" => session.redo().map_err(SessionError::from),
        "undoTurn" => session.undo_turn(turn.0, turn.1),
        "redoTurn" => session.redo_turn(turn.0, turn.1),
        "jump" => session.go_back_to(step["revision"].as_i64().ok_or("no revision")?),
        "reload" => session
            .reload()
            .map(|_| session.snapshot())
            .map_err(SessionError::from),
        other => return Err(format!("no step {other}").into()),
    };
    Ok(match done {
        Ok(now) => json!({
            "revision": now.revision,
            "canUndo": now.can_undo,
            "canRedo": now.can_redo,
            "undoStop": now.undo_stop,
            "problem": now.history_problem,
        }),
        Err(SessionError::Refused(refusal)) => json!({"message": refusal.message}),
        Err(SessionError::Project(error)) => json!({"message": error.message}),
    })
}

fn edit(step: &Value) -> Edit {
    let agent = step.get("agent").map(|agent| AgentEdit {
        is_dry_run: step["dryRun"] == true,
        ..AgentEdit::new(text(agent, "turnId"))
    });
    Edit {
        base_revision: step["baseRevision"].as_i64(),
        summary: optional_text(step, "summary"),
        agent,
        ..Edit::new(step["ops"].clone())
    }
}

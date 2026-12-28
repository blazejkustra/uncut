//! `project_undo` and `project_redo`: an agent outside Uncut takes back and puts back its own edits.

use serde_json::json;
use uncut_store::EditingSession;
use uncut_store::session::{OwnEdits, OwnStep, SessionError, StepRefusal};

use super::made::{Edited, Editor, problems_of};
use super::{Call, ToolAnswer};

#[derive(Clone, Copy)]
enum Step {
    Undo,
    Redo,
}

pub async fn undo(call: Call) -> ToolAnswer {
    make(call, Step::Undo).await
}

pub async fn redo(call: Call) -> ToolAnswer {
    make(call, Step::Redo).await
}

async fn make(call: Call, step: Step) -> ToolAnswer {
    let caller = call.caller;
    let own = caller.own_edits();
    let (told, stepped) = tokio::sync::oneshot::channel();
    let making = move |session: &mut EditingSession, by: &Editor| {
        let before = session.revision();
        let edited = step.make(session, by, &own);
        let revision = Some(session.revision()).filter(|now| *now != before);
        let _ = told.send((revision, edited.given));
        edited
    };
    let answer = caller.edit(Box::new(making)).await;
    let (revision, given) = stepped.await.unwrap_or_default();
    if let Some(revision) = revision {
        caller.made(revision);
    }
    if let Some(given) = given {
        caller.saw(given).await;
    }
    answer
}

impl Step {
    fn make(self, session: &mut EditingSession, by: &Editor, own: &OwnEdits) -> Edited {
        let others = by.others(session);
        let made = match self {
            Self::Undo => session.undo_own(own, &by.turn),
            Self::Redo => session.redo_own(own, &by.turn),
        };
        let OwnStep { edit, snapshot } = match made {
            Ok(made) => made,
            Err(StepRefusal::Session(error)) => return self.failed(&error),
            Err(refusal) => return Edited::refused(self.why_not(&refusal)),
        };
        let mut answer = match self {
            Self::Undo => json!({ "undone": edit }),
            Self::Redo => json!({ "redone": edit }),
        };
        answer["revision"] = snapshot.revision.into();
        others.add_to(&mut answer);
        Edited {
            given: others.given.map(|_| snapshot.revision),
            ..ToolAnswer::value(&answer).into()
        }
    }

    fn failed(self, error: &SessionError) -> Edited {
        let answer = json!({ "refused": error.to_string(), "details": problems_of(error) });
        ToolAnswer::refused_with(&answer).into()
    }

    fn why_not(self, refusal: &StepRefusal) -> String {
        let (done, back) = match self {
            Self::Undo => ("undone", "take back"),
            Self::Redo => ("redone", "put back"),
        };
        match refusal {
            StepRefusal::OfOthers(change) => format!(
                "Nothing was {done}: the newest change is \"{change}\", which you didn't make here, so it stays. Read the project, and ask the user before you change it."
            ),
            _ => format!("There is nothing of yours to {back}, so nothing was {done}."),
        }
    }
}

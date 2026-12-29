//! Whoever is in the shots stays in the picture when `format_change` gives a film another shape.

use serde_json::{Value, json};
use uncut_core::clip_box::Size;
use uncut_core::people::SeenInMedia;
use uncut_core::plan::{cuts_sides, keep_people, people_to_find};
use uncut_model::Project;
use uncut_protocol::agent::TurnEdit;
use uncut_store::EditingSession;

use super::arguments::{check_flag, is_on};
use super::made::{Edited, Editor};
use super::{Arguments, ToolAnswer};
use crate::hosts::Edit;
use crate::team::ToolCaller;

const FLAG: &str = "keepPeople";
const NOBODY: &str = "Nobody was seen in the shots, so they show the middle of their pictures.";
const RESHAPED: &str =
    "The film has another shape again by now, so nobody was kept in the picture for this one.";

/// Whether a call wants people looked for: when the shape cuts pictures at their sides, unless it
/// says otherwise.
pub(super) fn is_wanted(
    arguments: &Arguments,
    project: &Project,
    size: (f64, f64),
) -> Result<bool, String> {
    check_flag(arguments, FLAG)?;
    let is_left_out = !arguments.contains_key(FLAG);
    let keeps_places = is_on(arguments, "keepPlaces");
    Ok(!keeps_places && (is_on(arguments, FLAG) || is_left_out && cuts_sides(project, size)))
}

/// What to add to the answer of a call that changed the shape of the caller's film.
pub(super) async fn keep(caller: &ToolCaller, before: Size) -> Value {
    let (Some(view), Some(analyzer)) = (caller.view().await, &caller.hosts().analyzer) else {
        return json!({});
    };
    if people_to_find(&view.project, before).is_empty() {
        return json!({});
    }
    let now = Size::of_canvas(&view.project.canvas);
    let seen = match analyzer.people(Edit::of(&view), before).await {
        Ok(seen) => seen,
        Err(refusal) => return json!({ "people": not_looked_for(&refusal.message) }),
    };
    let make =
        move |session: &mut EditingSession, by: &Editor| make_on(session, by, (before, now), &seen);
    let answer = caller.edit(Box::new(make)).await;
    answer.fields().unwrap_or_default().into()
}

fn not_looked_for(why: &str) -> String {
    format!("Nobody was looked for, so the shots show the middle of their pictures. {why}")
}

fn make_on(
    session: &mut EditingSession,
    by: &Editor,
    (before, now): (Size, Size),
    seen: &SeenInMedia,
) -> Edited {
    let say = |words: &str| Edited::from(ToolAnswer::value(&json!({ "people": words })));
    if Size::of_canvas(&session.project().canvas) != now {
        return say(RESHAPED);
    }
    let plan = keep_people(session.project(), before, seen);
    if plan.ops.is_empty() {
        return say(NOBODY);
    }
    let after = match by.make(session, &plan.ops, &plan.summary) {
        Ok(after) => after,
        Err(error) => return say(&not_looked_for(&error.to_string())),
    };
    let others = by.others(session);
    let mut answer = json!({
        "people": "Whoever is in the shots stays in the picture. Someone who walks is followed.",
        "revision": after.revision,
    });
    others.add_to(&mut answer);
    Edited {
        answer: ToolAnswer::value(&answer),
        given: others.given,
        edit: Some(TurnEdit {
            revision: after.revision,
            lines: vec![plan.summary.clone()],
            summary: plan.summary,
            at: None,
            media: None,
        }),
        added_tracks: Vec::new(),
    }
}

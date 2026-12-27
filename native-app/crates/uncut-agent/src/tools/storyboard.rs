//! `storyboard_propose`: the shots of a film. It is the agent's plan: nobody approves it, and the user
//! may change it while the agent works.

use serde_json::{Value, json};
use uncut_protocol::agent::{ApprovedBy, CardKind, ItemCard, StoryboardStatus};

use super::{Call, ToolAnswer, stills};
use crate::team::{PlanPart, PlanSaved};

const NO_BEATS: &str = "beats are the shots of the film: give at least one with start, end, title, entry, exit and purpose.";
const BUILD: &str = "Go on and build it now, scene by scene: nobody has to approve it. The user may change shots while you work, and the answer of a later tool then says so. Propose again when the plan changes.";
const CHANGED_BY_USER: &str = "Not saved: the user changed the storyboard while you worked. Follow their shots below, and propose again only if something else has to change.";

pub async fn propose(call: Call) -> ToolAnswer {
    let given = Value::Object(call.arguments.clone());
    let proposed = crate::plan::storyboard(&given).filter(|it| !it.beats.is_empty());
    let Some(mut storyboard) = proposed else {
        return ToolAnswer::refused(NO_BEATS);
    };
    if call.caller.has_newer_storyboard().await {
        return ToolAnswer::refused(CHANGED_BY_USER);
    }
    let notes = stills::add(&call, &mut storyboard.beats).await;
    storyboard.status = StoryboardStatus::Approved;
    storyboard.approved_by = Some(ApprovedBy::Agent);
    storyboard.note = None;
    let part = PlanPart::Storyboard(storyboard.clone());
    match call.caller.save_plan(part).await {
        PlanSaved::Saved(_) => {}
        PlanSaved::ChangedByUser => return ToolAnswer::refused(CHANGED_BY_USER),
        PlanSaved::Failed(why) => {
            return ToolAnswer::refused(format!("Couldn't save the storyboard: {why}"));
        }
    }
    let mut answer = json!({ "saved": "storyboard.json", "shots": storyboard.beats.len() });
    if !notes.is_empty() {
        answer["stills"] = notes.join(" ").into();
    }
    answer["next"] = BUILD.into();
    let mut card = ItemCard::new(CardKind::Storyboard);
    let summary = storyboard.summary.clone();
    card.storyboard = Some(storyboard);
    call.caller.add_card(card, summary).await;
    ToolAnswer::value(&answer)
}

//! `storyboard_propose`: the shots of a film. It is the agent's plan: nobody approves it, and the user
//! may change it while the agent works.

use serde_json::{Value, json};
use uncut_protocol::agent::{
    AgentPlan, ApprovedBy, CardKind, ItemCard, Storyboard, StoryboardStatus,
};

use super::{Call, ToolAnswer, stills};
use crate::plan::save_storyboard;

const NO_BEATS: &str = "beats are the shots of the film: give at least one with start, end, title, entry, exit and purpose.";
const BUILD: &str = "Go on and build it now, scene by scene: nobody has to approve it. The user may change shots while you work, and the answer of a later tool then says so. Propose again when the plan changes.";
const CHANGED_BY_USER: &str = "Not saved: the user changed the storyboard while you worked. Follow their shots below, and propose again only if something else has to change.";

pub async fn propose(call: Call) -> ToolAnswer {
    let given = Value::Object(call.arguments.clone());
    let proposed = crate::plan::storyboard(&given).filter(|it| !it.beats.is_empty());
    let Some(mut storyboard) = proposed else {
        return ToolAnswer::refused(NO_BEATS);
    };
    if call.caller.has_unread_storyboard().await {
        return ToolAnswer::refused(CHANGED_BY_USER);
    }
    let notes = stills::add(&call, &mut storyboard.beats).await;
    storyboard.status = StoryboardStatus::Approved;
    storyboard.approved_by = Some(ApprovedBy::Agent);
    storyboard.note = None;
    let plan = match keep(&call, &storyboard).await {
        Ok(plan) => plan,
        Err(why) => return ToolAnswer::refused(why),
    };
    call.caller.planned(plan).await;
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

/// Saves it and gives the plan as it then is on disk.
async fn keep(call: &Call, storyboard: &Storyboard) -> Result<AgentPlan, String> {
    let (folder, storyboard) = (call.view.folder.clone(), storyboard.clone());
    let saved = tokio::task::spawn_blocking(move || {
        save_storyboard(&folder, storyboard)?;
        Ok::<_, std::io::Error>(crate::plan::load(&folder))
    });
    let saved = saved.await.map_err(|error| error.to_string())?;
    saved.map_err(|error| format!("Couldn't save the storyboard: {error}"))
}

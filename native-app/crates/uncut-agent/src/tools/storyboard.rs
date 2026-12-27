//! `storyboard_propose`: the shots of a film, which the user changes and approves before the agent
//! builds them.

use serde_json::{Value, json};
use uncut_compat::number::to_text;
use uncut_protocol::agent::{
    AgentPlan, Approval, ApprovedBy, CardKind, CardReply, ItemCard, Storyboard, StoryboardBeat,
    StoryboardStatus,
};

use super::{Call, ToolAnswer, stills};
use crate::message::nudge::asks_no_questions;
use crate::plan::save_storyboard;
use crate::team::{Patience, Verdict};

const NO_BEATS: &str = "beats are the shots of the film: give at least one with start, end, title, entry, exit and purpose.";
const BUILD: &str =
    "Build it now, scene by scene. Propose again only when beats come, go or change a lot.";

pub async fn propose(call: Call) -> ToolAnswer {
    let given = Value::Object(call.arguments.clone());
    let proposed = crate::plan::storyboard(&given).filter(|it| !it.beats.is_empty());
    let Some(mut storyboard) = proposed else {
        return ToolAnswer::refused(NO_BEATS);
    };
    let notes = stills::add(&call, &mut storyboard.beats).await;
    storyboard.status = StoryboardStatus::Proposed;
    storyboard.approved_by = None;
    storyboard.note = None;
    let plan = match keep(&call, &storyboard).await {
        Ok(plan) => plan,
        Err(why) => return ToolAnswer::refused(why),
    };
    let prompt = call.caller.prompt().await;
    let is_alone = asks_no_questions(&prompt, plan.brief.as_ref());
    call.caller.planned(plan).await;
    let (verdict, reply) = match is_alone {
        true => (Verdict::TimedOut, CardReply::default()),
        false => {
            let shown = storyboard.clone();
            let fill = move |card: &mut Approval| card.storyboard = Some(shown);
            let question = question(&storyboard.beats);
            let answer = call.caller.ask(&question, Patience::Question, fill);
            let answer = answer.await;
            (answer.verdict, answer.reply)
        }
    };
    let Some(outcome) = outcome_of(verdict, is_alone) else {
        return ToolAnswer::refused("The turn was stopped.");
    };
    let before = storyboard.beats.clone();
    settle(&mut storyboard, verdict, &reply);
    let plan = match keep(&call, &storyboard).await {
        Ok(plan) => plan,
        Err(why) => return ToolAnswer::refused(why),
    };
    call.caller.planned(plan).await;
    let mut card = ItemCard::new(CardKind::Storyboard);
    card.outcome = Some(outcome.name.to_string());
    card.storyboard = Some(storyboard.clone());
    call.caller.add_card(card, storyboard.summary.clone()).await;
    let mut answer = json!({ "approved": outcome.is_approved, "message": outcome.message });
    if let Some(note) = &storyboard.note {
        answer["userSaid"] = note.as_str().into();
    }
    if outcome.is_approved && before != storyboard.beats {
        answer["changedByUser"] = true.into();
        answer["beats"] = serde_json::to_value(&storyboard.beats).unwrap_or_default();
    }
    if !notes.is_empty() {
        answer["stills"] = notes.join(" ").into();
    }
    answer["next"] = match (outcome.is_approved, &storyboard.note) {
        (true, _) => BUILD.into(),
        (false, Some(_)) => "Change the storyboard as the user said and propose it again. Build nothing before it is approved.".into(),
        (false, None) => "Build nothing. Ask the user what should be different, or stop and ask in your reply.".into(),
    };
    ToolAnswer::value(&answer)
}

struct Outcome {
    name: &'static str,
    is_approved: bool,
    message: &'static str,
}

fn outcome_of(verdict: Verdict, is_alone: bool) -> Option<Outcome> {
    let (name, is_approved, message) = match verdict {
        Verdict::Stopped => return None,
        Verdict::Allowed => ("approved", true, "The user approved the storyboard."),
        Verdict::Refused => ("declined", false, "The user wants a different storyboard."),
        Verdict::TimedOut if is_alone => (
            "auto",
            true,
            "The user asked not to be asked, so the storyboard goes ahead as it is.",
        ),
        Verdict::TimedOut => (
            "auto",
            true,
            "Nobody answered in 15 minutes, so the storyboard goes ahead as it is. Say so in your reply.",
        ),
    };
    Some(Outcome {
        name,
        is_approved,
        message,
    })
}

fn settle(storyboard: &mut Storyboard, verdict: Verdict, reply: &CardReply) {
    (storyboard.status, storyboard.approved_by) = match verdict {
        Verdict::Allowed => (StoryboardStatus::Approved, Some(ApprovedBy::User)),
        Verdict::TimedOut => (StoryboardStatus::Approved, Some(ApprovedBy::Setting)),
        Verdict::Refused | Verdict::Stopped => (StoryboardStatus::Declined, None),
    };
    let note = reply.note.as_deref().map(str::trim);
    storyboard.note = note.filter(|note| !note.is_empty()).map(str::to_string);
    let changed = reply.beats.as_ref().filter(|beats| !beats.is_empty());
    if let Some(beats) = changed {
        storyboard.beats.clone_from(beats);
    }
}

fn question(beats: &[StoryboardBeat]) -> String {
    let seconds = beats.iter().map(|beat| beat.end).fold(0.0, f64::max);
    let shots = match beats.len() {
        1 => "1 shot".to_string(),
        count => format!("{count} shots"),
    };
    let seconds = to_text((seconds * 10.0).round() / 10.0);
    format!("Build this storyboard? {shots}, {seconds} s")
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

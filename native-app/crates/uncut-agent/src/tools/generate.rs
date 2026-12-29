//! `generate_media`: sounds, pictures and videos, some of which cost the user money.

use serde_json::{Map, Value, json};
use uncut_compat::json::number;
use uncut_compat::number::{round, to_fixed};
use uncut_model::JsonField;
use uncut_protocol::GenerateKind;
use uncut_protocol::agent::TurnEdit;

use super::import::{facts_of, line_of};
use super::{Call, ToolAnswer};
use crate::hosts::{Generated, Generators, MakeAsked, Priced};
use crate::team::{Asks, MOST_SPENT, Patience, ToolCaller, Verdict};

/// In dollars. What costs more is asked about.
const ASKED_OVER: f64 = 1.0;
const CHEAPER: &str = "Don't try again in this turn unless the user asks; suggest something cheaper or generate.svg if it fits.";

pub async fn generate(call: Call) -> ToolAnswer {
    let Some(host) = call.caller.hosts().generators.clone() else {
        return ToolAnswer::refused("Nothing here can generate media.");
    };
    let priced = match host.price(call.arguments.clone()).await {
        Ok(priced) => priced,
        Err(refusal) => return ToolAnswer::refused(refusal.message),
    };
    if priced.biller.as_ref().is_some_and(|biller| !biller.has_key) {
        return without_key(&priced, &*host).await;
    }
    let estimate = priced.estimate;
    let spent = call.caller.spent().await;
    if estimate > 0.0 && spent + estimate > MOST_SPENT {
        return past_the_cap(spent);
    }
    let is_asked = match call.caller.has_window() {
        true => estimate > ASKED_OVER,
        false => estimate > 0.0 || priced.biller.is_some(),
    };
    if is_asked && let Some(refusal) = ask(&call.caller, &priced).await {
        return refusal;
    }
    if !call.caller.reserve(estimate).await {
        return past_the_cap(call.caller.spent().await);
    }
    let asked = MakeAsked {
        opening: call.view.opening,
        turn: call.caller.turn().to_string(),
        arguments: call.arguments.clone(),
        work: call.caller.work().clone(),
    };
    let (caller, fps) = (call.caller.clone(), call.view.project.canvas.fps);
    let made = call.caller.to_the_end(async move {
        match host.make(asked).await {
            Ok(Ok(made)) => {
                caller.settle(estimate, made.cost).await;
                Ok(put_down(&caller, &made, fps).await)
            }
            Ok(Err(why)) => {
                let cost = if why.may_have_cost { estimate } else { 0.0 };
                caller.settle(estimate, cost).await;
                Err(why.message)
            }
            Err(refusal) => {
                caller.settle(estimate, 0.0).await;
                Err(refusal.message)
            }
        }
    });
    match made.await {
        Some(Ok(answer)) => ToolAnswer::value(&answer),
        Some(Err(why)) => ToolAnswer::refused(format!("Nothing was generated: {why}")),
        None => ToolAnswer::refused("Nothing was generated: Uncut is closing."),
    }
}

fn dollars(amount: f64) -> String {
    format!("${}", to_fixed(amount, 2))
}

fn past_the_cap(spent: f64) -> ToolAnswer {
    ToolAnswer::refused(format!(
        "That would take this turn past {} of estimated spend ({} so far). Nothing was generated; the user can generate more from the Generate tab.",
        dollars(MOST_SPENT),
        dollars(spent)
    ))
}

async fn without_key(priced: &Priced, host: &dyn Generators) -> ToolAnswer {
    let Some(biller) = &priced.biller else {
        return ToolAnswer::refused("Nothing was generated.");
    };
    let keys = host.keys().await.unwrap_or_default().into_iter();
    let keys: Map<_, _> = keys.map(|(id, is_set)| (id, is_set.into())).collect();
    let needs = &biller.needs_key;
    ToolAnswer::refused_with(&json!({
        "needsKey": biller.id,
        "keys": keys,
        "message": format!("{needs}. Nothing was generated."),
        "next": format!("Tell the user it {}: they add it in Settings › Keys (Uncut never asks for it in chat; don't ask them to paste it here). For a picture or a simple animation you can draw it yourself with generate.svg.", needs.to_lowercase()),
    }))
}

/// None when the user allows what it costs.
async fn ask(caller: &ToolCaller, priced: &Priced) -> Option<ToolAnswer> {
    let what = match priced.kind {
        GenerateKind::Video => {
            let seconds = priced.seconds.unwrap_or(4.0);
            let veo = if priced.generator == "generate.veo" {
                "Veo "
            } else {
                ""
            };
            format!("a {seconds} s {veo}video")
        }
        GenerateKind::Audio => "a sound".to_string(),
        GenerateKind::Image => "a picture".to_string(),
    };
    let estimate = priced.estimate;
    let key = priced.biller.as_ref().map_or("", |biller| &biller.name);
    let price = dollars(estimate);
    let text = format!("Generate {what}, about {price} on your {key} key");
    let fill = move |card: &mut uncut_protocol::agent::Approval| card.estimate = estimate;
    let (asks, patience) = (Asks::Generate, Patience::Approval);
    let answer = caller.ask(asks, &text, patience, fill).await;
    let message = match answer.map(|answer| answer.verdict) {
        Ok(Verdict::Allowed) => return None,
        Err(why) => why,
        Ok(Verdict::Refused) => format!(
            "The user didn't allow it (about {price} on their {key} key). Nothing was generated."
        ),
        Ok(Verdict::TimedOut) => "Nobody answered the approval in the Agent tab within 2 minutes, so nothing was generated.".to_string(),
        Ok(Verdict::Stopped) => "The turn was stopped, so nothing was generated.".to_string(),
    };
    Some(ToolAnswer::refused_with(
        &json!({ "approved": false, "message": message, "next": CHEAPER }),
    ))
}

/// The edit goes on the turn, and the agent hears what came of it.
async fn put_down(caller: &ToolCaller, made: &Generated, fps: f64) -> Value {
    let Some(media) = made.arrived.media.first() else {
        return json!({ "note": "It was made, but it isn't in the project's media." });
    };
    let fps = match &made.arrived.edit {
        Some((_, project)) => project.canvas.fps,
        None => fps,
    };
    let mut answer = facts_of(media, fps);
    if let Some((revision, project)) = &made.arrived.edit {
        let edit = TurnEdit {
            revision: *revision,
            summary: format!("Generated {}", media.name),
            lines: vec![line_of(media, project)],
            at: None,
            media: Some(vec![media.id.clone()]),
        };
        caller.note_edit(edit, false).await;
        answer["revision"] = (*revision).into();
    }
    answer["model"] = made.model.as_str().into();
    answer["estimatedCost"] = number(round(made.cost * 1000.0) / 1000.0);
    if made.cost > 0.0 {
        answer["turnSpend"] = number(caller.spent().await);
    }
    let place = match media.kind.to_value() == "audio" {
        true => " on an audio track",
        false => " (a clip on the main track, or with a start on a video track above it)",
    };
    answer["note"] = format!("In Media › Generated with its prompt (an edit of this turn: Undo turn removes it). Place it with timeline_edit{place}.").into();
    answer
}

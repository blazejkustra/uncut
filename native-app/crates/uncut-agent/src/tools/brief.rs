//! `brief_write`: what the film is, before anything is built.

use serde_json::{Map, Value, json};
use uncut_protocol::agent::{Author, Brief, CardKind, ItemCard, Weight};

use super::{Call, ToolAnswer};
use crate::message::brand::Skill;
use crate::plan::{
    CATEGORIES, Rubric, guessed_type, is_video_type, sound_words, suggested_skills, video_types,
};
use crate::team::{PlanPart, PlanSaved};

const NO_FILM: &str = "film is the video in one sentence; write the whole brief (film, audience, duration, formats, assets, visual, hardLines, deliverables).";
const CHANGED_BY_USER: &str = "Not saved: the user changed the brief while you worked. Follow theirs below, and write it again only if something else has to change.";

pub async fn write(call: Call) -> ToolAnswer {
    let kind = call.arguments.get("type").map(Value::as_str);
    if kind.is_some_and(|kind| !kind.is_some_and(is_video_type)) {
        let known: Vec<_> = video_types().collect();
        return ToolAnswer::refused(format!("type is one of {}.", known.join(", ")));
    }
    let given = Value::Object(call.arguments.clone());
    let Some(given) = crate::plan::brief(&given).filter(|brief| !brief.film.trim().is_empty())
    else {
        return ToolAnswer::refused(NO_FILM);
    };
    let brand = call.caller.brand().await;
    let brief = completed(given, brand.active.kit.is_some());
    let plan = match call.caller.save_plan(PlanPart::Brief(brief)).await {
        PlanSaved::Saved(plan) => plan,
        PlanSaved::ChangedByUser => return ToolAnswer::refused(CHANGED_BY_USER),
        PlanSaved::Failed(why) => {
            return ToolAnswer::refused(format!("Couldn't save the brief: {why}"));
        }
    };
    let Some(brief) = plan.brief.clone() else {
        return ToolAnswer::refused("The brief was saved, but it can't be read back.");
    };
    let has_storyboard = plan.storyboard.is_some();
    let request = call.caller.request().await;
    let mut card = ItemCard::new(CardKind::Brief);
    card.brief = Some(brief.clone());
    call.caller.add_card(card, brief.film.clone()).await;
    let used = &brand.active.skills;
    let rubric = Rubric::of(Some(&brief), used, brand.active.kit.is_some(), &request);
    let suggested = brief.skills.iter().flatten();
    let suggested = suggested.filter(|id| !used.contains(id));
    let suggested: Vec<_> = suggested
        .filter_map(|id| brand.skills.iter().find(|skill| skill.id == *id))
        .collect();
    ToolAnswer::value(&answer(&brief, &rubric, &suggested, has_storyboard))
}

fn completed(mut brief: Brief, has_kit: bool) -> Brief {
    brief.by = Some(Author::Agent);
    if brief.kind.is_none() {
        brief.kind = guessed_type(&brief).map(str::to_string);
    }
    if brief.skills.is_none() {
        brief.skills = Some(suggested_skills(&brief, has_kit));
    }
    brief
}

fn answer(brief: &Brief, rubric: &Rubric, suggested: &[&Skill], has_storyboard: bool) -> Value {
    let weights = CATEGORIES.iter().map(|category| {
        let weight = match rubric.weight(category) {
            Weight::Required => "required",
            Weight::Optional => "optional",
            Weight::Na => "not scored",
        };
        (category.to_string(), weight.into())
    });
    let skills = suggested
        .iter()
        .map(|skill| json!({ "id": skill.id, "name": skill.name }));
    let note = match suggested.is_empty() {
        true => {
            "Follow the skills this project uses where the user's own direction doesn't decide."
        }
        false => {
            "Read each suggested skill that fits with skill_read before you build (no need to ask the user; leave out one the brief says it doesn't want)."
        }
    };
    let next = match has_storyboard {
        true => {
            "If the brief changed the plan, propose the storyboard again with storyboard_propose."
        }
        false => {
            "Now propose the storyboard with storyboard_propose, then build it. Nobody has to approve either."
        }
    };
    json!({
        "saved": "brief.json",
        "type": brief.kind.as_deref().unwrap_or("none (judged as a short product video)"),
        "suggestedSkills": skills.collect::<Vec<_>>(),
        "skillsNote": note,
        "rubric": weights.collect::<Map<_, _>>(),
        "sound": sound_words(rubric.sound),
        "next": next,
    })
}

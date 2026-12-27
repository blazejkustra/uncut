//! `project_check`.

use super::{Call, ToolAnswer, arguments};
use crate::hosts::{ChecksAsked, Edit};
use crate::plan::{request_of, sound_profile};

pub async fn check(call: Call) -> ToolAnswer {
    let Some(host) = &call.caller.hosts().workshop else {
        return ToolAnswer::refused(super::modules::NOT_HERE);
    };
    let severity = match call.arguments.get("severity") {
        None => None,
        Some(value) => match value.as_str() {
            Some(severity @ ("warn" | "info")) => Some(severity.to_owned()),
            _ => return ToolAnswer::refused(r#"severity must be "warn" or "info"."#),
        },
    };
    // The fixes are planned for this revision, so the agent may edit from it.
    call.caller.may_edit_from(call.view.revision).await;
    let folder = call.view.folder.clone();
    let plan = tokio::task::spawn_blocking(move || crate::plan::load(&folder)).await;
    let plan = plan.unwrap_or_default();
    let turns = call.caller.renew_plan(plan.clone()).await;
    let now = turns.iter().find(|turn| turn.id == call.caller.turn());
    let request = request_of(
        turns.iter().map(|turn| turn.prompt.as_str()),
        now.map_or("", |turn| &turn.prompt),
    );
    let asked = ChecksAsked {
        rules: arguments::texts(&call.arguments, "rules").unwrap_or_default(),
        severity,
        sound: sound_profile(plan.brief.as_ref(), &request),
        intended: plan.intended.unwrap_or_default(),
    };
    match host.check(Edit::of(&call.view), asked).await {
        Ok(found) => ToolAnswer::value(&found),
        Err(refusal) => ToolAnswer::refused(refusal.message),
    }
}

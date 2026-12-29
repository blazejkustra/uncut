//! `project_check`.

use std::sync::Arc;

use super::{Call, ToolAnswer, arguments};
use crate::hosts::{ChecksAsked, Edit};
use crate::plan::checks_for;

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
    let (plan, turns) = call.caller.renew_plan().await;
    let request = call.caller.request_in(&turns);
    let brand = call.caller.brand().await;
    let asked = ChecksAsked {
        rules: arguments::texts(&call.arguments, "rules").unwrap_or_default(),
        severity,
        ..checks_for(Arc::unwrap_or_clone(plan), &brand.active.skills, &request)
    };
    match host.check(Edit::of(&call.view), asked).await {
        Ok(found) => ToolAnswer::value(&found),
        Err(refusal) => ToolAnswer::refused(refusal.message),
    }
}

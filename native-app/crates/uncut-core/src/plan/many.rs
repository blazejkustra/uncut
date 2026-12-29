use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::Id;

use super::desk::Desk;
use super::{Plan, Planned};

/// One edit of several items.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManyPlan {
    pub plan: Plan,
    /// The items it changes.
    pub items: Vec<Id>,
}

/// Plans an edit for each item, each on the timeline as the ones before leave it. Items it can't be
/// done to are left out; when that is all of them, the answer is why not for the first. `summary`
/// says what the edit of several is called, from their number and what the last one is called.
pub fn plan_for_all(
    desk: &Desk,
    items: &[Id],
    plan: impl Fn(&Desk, &str) -> Planned,
    summary: impl Fn(usize, &str) -> String,
) -> Planned<ManyPlan> {
    let mut seen = HashSet::new();
    let mut many = ManyPlan::default();
    let mut refused = None;
    let mut current: Option<Desk> = None;
    for item in items.iter().filter(|item| seen.insert(*item)) {
        let on = current.as_ref().unwrap_or(desk);
        let step = plan(on, item).and_then(|plan| {
            let after = on.draft(&plan.ops)?;
            Ok((plan, after))
        });
        match step {
            Ok((plan, _)) if plan.is_empty() => {}
            Ok((plan, after)) => {
                many.plan.ops.extend(plan.ops);
                many.plan.summary = plan.summary;
                many.items.push(item.clone());
                current = Some(Desk::new(Arc::clone(&after)));
            }
            Err(why) => {
                refused.get_or_insert(why);
            }
        }
    }
    match (many.items.len(), refused) {
        (0, Some(why)) => return Err(why),
        (0 | 1, _) => {}
        (count, _) => many.plan.summary = summary(count, &many.plan.summary),
    }
    Ok(many)
}

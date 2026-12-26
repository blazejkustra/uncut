use super::{Call, ToolAnswer};
use crate::message::{directions, join, plan};

/// The user's messages and what is planned, read again.
pub async fn read(call: Call) -> ToolAnswer {
    let folder = call.view.folder.clone();
    let plan = tokio::task::spawn_blocking(move || crate::plan::load(&folder)).await;
    let plan = plan.unwrap_or_default();
    let block = plan::block(&plan);
    let turns = call.caller.renew_plan(plan).await;
    let directions = directions::block(turns.iter().map(|turn| &**turn));
    match join([directions.as_str(), &block]) {
        planned if planned.is_empty() => {
            ToolAnswer::text("Nothing is planned: no brief, storyboard or review yet.")
        }
        planned => ToolAnswer::text(planned),
    }
}

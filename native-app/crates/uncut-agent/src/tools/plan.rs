use super::{Call, ToolAnswer};
use crate::message::{directions, join, plan};

/// The user's messages and what is planned, read again.
pub async fn read(call: Call) -> ToolAnswer {
    let (plan, turns) = call.caller.renew_plan().await;
    let block = plan::block(&plan);
    let directions = directions::block(turns.iter().map(|turn| &**turn));
    match join([directions.as_str(), &block]) {
        planned if planned.is_empty() => {
            ToolAnswer::text("Nothing is planned: no brief, storyboard or review yet.")
        }
        planned => ToolAnswer::text(planned),
    }
}

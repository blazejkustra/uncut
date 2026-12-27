use std::sync::Arc;

use serde_json::Value;
use uncut_protocol::Answer;

use super::{Call, ToolAnswer};
use crate::hosts::{Analyzer, Edit};

const NOT_HERE: &str = "Nothing here can analyse media.";

pub async fn analyze(call: Call) -> ToolAnswer {
    ask(call, |host, edit, arguments| host.analyze(edit, arguments)).await
}

pub async fn rank(call: Call) -> ToolAnswer {
    ask(call, |host, edit, arguments| host.rank(edit, arguments)).await
}

pub async fn beat_grid(call: Call) -> ToolAnswer {
    ask(call, |host, edit, arguments| {
        host.beat_grid(edit, arguments)
    })
    .await
}

pub async fn read_transcript(call: Call) -> ToolAnswer {
    ask(call, |host, edit, arguments| {
        host.transcript(edit, arguments)
    })
    .await
}

async fn ask(
    call: Call,
    tool: impl FnOnce(&Arc<dyn Analyzer>, Edit, Value) -> Answer<Value>,
) -> ToolAnswer {
    let Some(host) = &call.caller.hosts().analyzer else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let edit = Edit {
        folder: call.view.folder.clone(),
        revision: call.view.revision,
        project: call.view.project.clone(),
    };
    match tool(host, edit, Value::Object(call.arguments)).await {
        Ok(told) => ToolAnswer::value(&told),
        Err(refusal) => ToolAnswer::refused(refusal.message),
    }
}

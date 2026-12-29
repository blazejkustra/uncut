use serde_json::Value;

use super::outline::{self, Asked, Range};
use super::{Arguments, Call, ToolAnswer};

const MOST_ITEMS: usize = 100;

pub async fn read(call: Call) -> ToolAnswer {
    let Call {
        arguments,
        view,
        caller,
    } = call;
    caller.saw(view.revision).await;
    let read = tokio::task::spawn_blocking(move || {
        if arguments.get("detail").and_then(Value::as_str) == Some("full") {
            return ToolAnswer::value(&outline::full(&view.project, view.revision));
        }
        let asked = asked(&arguments);
        ToolAnswer::value(&outline::summary(&view.project, view.revision, &asked))
    });
    read.await
        .unwrap_or_else(|_| ToolAnswer::refused("The project couldn't be read."))
}

fn asked(arguments: &Arguments) -> Asked {
    let items = arguments
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    let range = arguments.get("range").and_then(|range| {
        Some(Range {
            start: range["start"].as_f64()?,
            end: range["end"].as_f64()?,
        })
    });
    let items = items
        .filter_map(Value::as_str)
        .take(MOST_ITEMS)
        .map(str::to_string);
    Asked {
        range,
        items: items.collect(),
        is_every_field: arguments.get("detail").and_then(Value::as_str) == Some("items"),
    }
}

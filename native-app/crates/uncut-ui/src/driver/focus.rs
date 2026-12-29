//! macOS calls nothing focused in a window that isn't the key window, which a driven one never is.
//! GPUI still knows what has the focus.

use serde_json::{Value, json};

/// Marks the node that GPUI says is focused, among those of the same name in the same order.
pub fn mark(tree: &mut [Value], known: &str) {
    let Ok(known) = serde_json::from_str::<Value>(known) else {
        return;
    };
    let field = |name: &str| known[name].as_str();
    let focus = field("active_descendant_focus").or(field("gpui_focus"));
    let (Some(root), Some(focus)) = (field("root"), focus) else {
        return;
    };
    let label = label_of(&known, focus);
    let mut before = 0;
    if !count_until(&known, root, focus, label, &mut before) {
        return;
    }
    let mut same = tree.iter_mut().filter(|node| node["name"] == *label);
    if let Some(node) = same.nth(before) {
        node["focused"] = json!(true);
    }
}

fn label_of<'a>(known: &'a Value, id: &str) -> &'a str {
    known["nodes"][id]["aria"]["label"].as_str().unwrap_or("")
}

fn count_until(known: &Value, at: &str, focus: &str, label: &str, before: &mut usize) -> bool {
    if at == focus {
        return true;
    }
    if label_of(known, at) == label {
        *before += 1;
    }
    let children = known["nodes"][at]["children"].as_array();
    let mut children = children.into_iter().flatten().filter_map(Value::as_str);
    children.any(|child| count_until(known, child, focus, label, before))
}

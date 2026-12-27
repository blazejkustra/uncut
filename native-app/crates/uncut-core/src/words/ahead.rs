use uncut_model::{Op, Project};

use super::describe_op;

const VERBS: [(&str, &str); 36] = [
    ("Added", "Add"),
    ("Animated", "Animate"),
    ("Changed", "Change"),
    ("Cleared", "Clear"),
    ("Closed", "Close"),
    ("Cut", "Cut"),
    ("Deleted", "Delete"),
    ("Extended", "Extend"),
    ("Faded", "Fade"),
    ("Hid", "Hide"),
    ("Keyframed", "Keyframe"),
    ("Left", "Leave"),
    ("Locked", "Lock"),
    ("Marked", "Mark"),
    ("Moved", "Move"),
    ("Muted", "Mute"),
    ("Nested", "Nest"),
    ("Panned", "Pan"),
    ("Put", "Put"),
    ("Removed", "Remove"),
    ("Reopened", "Reopen"),
    ("Reset", "Reset"),
    ("Resolved", "Resolve"),
    ("Restyled", "Restyle"),
    ("Rolled", "Roll"),
    ("Set", "Set"),
    ("Showed", "Show"),
    ("Slipped", "Slip"),
    ("Soloed", "Solo"),
    ("Split", "Split"),
    ("Swapped", "Swap"),
    ("Trimmed", "Trim"),
    ("Turned", "Turn"),
    ("Unlocked", "Unlock"),
    ("Unmuted", "Unmute"),
    ("Unsoloed", "Unsolo"),
];

/// What an op would do, for somebody who still has to allow it: "Delete Harbour".
pub fn announce_op(op: &Op, project: &Project) -> String {
    if let Op::EditSequence(op) = op {
        let inner = op.ops.iter().map(|op| announce_op(op, project));
        let inner = inner.collect::<Vec<_>>().join("; ");
        return format!("In sequence {}: {inner}", op.sequence);
    }
    let line = describe_op(op, project, None);
    let (verb, rest) = line.split_once(' ').unwrap_or((&line, ""));
    let known = VERBS.iter().find(|(done, _)| *done == verb);
    match known {
        Some((_, verb)) => format!("{verb} {rest}").trim_end().to_owned(),
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use uncut_model::JsonField;

    use super::*;

    #[test]
    fn a_card_says_what_will_happen() {
        let project = Project::from_value(json!({
            "format": "uncut/0", "name": "A", "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [], "tracks": [],
        }));
        let project = project.unwrap();
        let said = |op: Value| announce_op(&Op::from_value(op).unwrap(), &project);
        let delete = json!({ "op": "delete_item", "item": "Harbour" });
        assert_eq!(said(delete.clone()), "Delete Harbour");
        let hide = json!({ "op": "update_track", "track": "music", "set": { "hidden": true } });
        assert_eq!(said(hide), "Hide track music");
        let gap = json!({ "op": "update_item", "item": "a", "set": { "gap": 30 } });
        assert!(said(gap).starts_with("Leave a "));
        let inside = json!({ "op": "edit_sequence", "sequence": "intro", "ops": [delete, { "op": "trim_item", "item": "a", "edge": "end", "frames": 30 }] });
        assert_eq!(
            said(inside),
            "In sequence intro: Delete Harbour; Trim a by 1.0s at the end"
        );
    }
}

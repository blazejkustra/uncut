//! Where the native app is meant to answer in another way than the TypeScript app did.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::Value;

const PINNED_BEFORE: &str = "' && (\nunset CDPATH; cd() { builtin cd \"$@\" || exit 1; }\n";

/// The cases of `stricter.tsv`, which lies beside the recorded ones: an id and why for each.
#[derive(Default)]
pub struct Stricter {
    waiting: BTreeMap<String, String>,
}

impl Stricter {
    pub fn beside(cases: &Path) -> Result<Self> {
        let file = cases.with_file_name("stricter.tsv");
        if !file.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(&file).with_context(|| file.display().to_string())?;
        let lines = text.lines().filter(|line| !line.starts_with('#'));
        let waiting = lines.map(|line| {
            let split = line.split_once('\t');
            let (id, why) = split.with_context(|| format!("no reason in {line}"))?;
            Ok((id.to_string(), why.to_string()))
        });
        let waiting = waiting.collect::<Result<_>>()?;
        Ok(Self { waiting })
    }

    /// Whether this case is listed, and the answer asks where the other one let through.
    pub fn takes(&mut self, id: &str, expected: &Value, answer: &Value) -> bool {
        is_stricter(&expected["ok"], &answer["ok"]) && self.waiting.remove(id).is_some()
    }

    pub fn left(self) -> impl Iterator<Item = String> {
        let ids = self.waiting.into_keys();
        ids.map(|id| format!("{id} is in stricter.tsv, and the answer isn't stricter"))
    }
}

fn is_stricter(expected: &Value, answer: &Value) -> bool {
    if expected["kind"] == "allow" {
        return answer["kind"] == "ask" && answer["updatedInput"] == expected["updatedInput"];
    }
    let rules = |settings: &Value| settings["permissions"]["ask"].as_array().cloned();
    let (Some(asked), Some(asks)) = (rules(expected), rules(answer)) else {
        return false;
    };
    let mut without = answer.clone();
    without["permissions"]["ask"] = expected["permissions"]["ask"].clone();
    asks.len() > asked.len() && asked.iter().all(|rule| asks.contains(rule)) && without == *expected
}

/// The same line and the same folder, in the clean shell that the native app puts around them.
pub fn in_a_clean_shell(expected: &mut Value) {
    let Some(command) = expected.pointer_mut("/ok/updatedInput/command") else {
        return;
    };
    if let Some(line) = command.as_str().and_then(clean) {
        *command = line.into();
    }
}

fn clean(pinned: &str) -> Option<String> {
    let (folder, line) = pinned.strip_prefix("cd ")?.split_once(PINNED_BEFORE)?;
    let line = line.strip_suffix("\n)")?;
    let script = format!(
        "cd {folder}' || exit 1\nunset CDPATH; cd() {{ command cd \"$@\" || exit 1; }}\n{line}"
    );
    Some(format!("/bin/sh -c '{}'", script.replace('\'', r"'\''")))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_a_question_in_place_of_a_yes_is_stricter() {
        let settings =
            |asks: &[&str], deny: &str| json!({ "permissions": { "ask": asks, "deny": deny } });
        let allow = json!({ "kind": "allow" });
        let ask = json!({ "kind": "ask", "title": "Edit a file" });
        assert!(is_stricter(&allow, &ask));
        assert!(!is_stricter(&ask, &allow));
        assert!(!is_stricter(&json!({ "kind": "deny" }), &ask));
        assert!(!is_stricter(
            &json!({ "kind": "allow", "updatedInput": 1 }),
            &ask
        ));
        assert!(is_stricter(
            &settings(&["a"], "x"),
            &settings(&["a", "b"], "x")
        ));
        assert!(!is_stricter(
            &settings(&["a", "b"], "x"),
            &settings(&["a"], "x")
        ));
        assert!(!is_stricter(
            &settings(&["a"], "x"),
            &settings(&["b", "c"], "x")
        ));
        assert!(!is_stricter(
            &settings(&["a"], "x"),
            &settings(&["a", "b"], "y")
        ));
    }
}

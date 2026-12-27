use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

/// The differences of accepted.tsv.
pub struct Accepted(Vec<Difference>);

struct Difference {
    method: String,
    kind: Kind,
}

enum Kind {
    Absent(String),
    Adds(String),
    /// These keys of the item with this id.
    Differs(String, Vec<String>),
    /// Items that are local aren't ready here and say why.
    LocalNotReady,
    /// This message of a refusal has these words here.
    Says(String, String),
    Waits,
}

impl Accepted {
    pub fn read(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path).with_context(|| path.display().to_string())?;
        let lines = text.lines().filter(|line| !line.starts_with('#'));
        let differences = lines.map(|line| difference(line).with_context(|| line.to_string()));
        Ok(Self(differences.collect::<Result<_>>()?))
    }

    /// The keys an answer of this method has to leave out.
    pub fn absent_from<'a>(&'a self, method: &'a str) -> impl Iterator<Item = &'a str> {
        self.of(method).filter_map(|kind| match kind {
            Kind::Absent(key) => Some(key.as_str()),
            _ => None,
        })
    }

    /// The keys that objects in an answer of this method may have beside those of the recording.
    pub fn added_to<'a>(&'a self, method: &'a str) -> impl Iterator<Item = &'a str> {
        self.of(method).filter_map(|kind| match kind {
            Kind::Adds(key) => Some(key.as_str()),
            _ => None,
        })
    }

    /// Takes what may differ in the items of a list from the recording into the answer, where it does
    /// differ. The list is the answer or a field of it.
    pub fn settle_items(&self, method: &str, expected: &Value, answer: &mut Value) {
        if let (Some(expected), Some(answer)) = (expected.as_object(), answer.as_object_mut()) {
            for (key, field) in answer.iter_mut() {
                self.settle_items(method, expected.get(key).unwrap_or(&Value::Null), field);
            }
        }
        let (Some(expected), Some(answer)) = (expected.as_array(), answer.as_array_mut()) else {
            return;
        };
        for (expected, item) in expected.iter().zip(answer) {
            for kind in self.of(method) {
                match kind {
                    Kind::Differs(id, keys) if expected["id"] == **id => {
                        take_over(keys, expected, item);
                    }
                    Kind::LocalNotReady if is_local_not_ready(expected, item) => {
                        take_over(&["ready", "needs"], expected, item);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Takes the message of a refusal from the recording when the answer has the words meant for it.
    pub fn settle_message(&self, method: &str, expected: &Value, answer: &mut Value) {
        let is_meant = self.of(method).any(|kind| match kind {
            Kind::Says(recorded, own) => {
                expected["message"] == **recorded && answer["message"] == **own
            }
            _ => false,
        });
        if is_meant {
            take_over(&["message"], expected, answer);
        }
    }

    /// Whether nobody has built the method yet.
    pub fn waits(&self, method: &str) -> bool {
        self.of(method).any(|kind| matches!(kind, Kind::Waits))
    }

    fn of<'a>(&'a self, method: &'a str) -> impl Iterator<Item = &'a Kind> {
        let same = self.0.iter().filter(move |known| known.method == method);
        same.map(|known| &known.kind)
    }
}

fn take_over(keys: &[impl AsRef<str>], expected: &Value, item: &mut Value) {
    let Some(item) = item.as_object_mut() else {
        return;
    };
    for key in keys.iter().map(AsRef::as_ref) {
        match expected.get(key) {
            Some(value) => item.insert(key.to_string(), value.clone()),
            None => item.shift_remove(key),
        };
    }
}

fn is_local_not_ready(expected: &Value, item: &Value) -> bool {
    let is_local = expected["local"] == json!(true) && expected["ready"] == json!(true);
    let has_reason = item["needs"].as_str().is_some_and(|why| !why.is_empty());
    is_local && item["ready"] == json!(false) && has_reason
}

fn difference(line: &str) -> Result<Difference> {
    let mut columns = line.split('\t');
    let method = columns.next().context("no method")?.to_string();
    let what = columns.next().context("no difference")?;
    columns.next().context("no reason")?;
    let kind = match what.split_once(' ') {
        Some(("absent", key)) => Kind::Absent(key.to_string()),
        Some(("adds", key)) => Kind::Adds(key.to_string()),
        Some(("differs", item)) => {
            let mut words = item.split(' ').map(str::to_string);
            Kind::Differs(words.next().context("no id")?, words.collect())
        }
        Some(("not", "ready")) => Kind::LocalNotReady,
        Some(("says", words)) => {
            let (recorded, own) = words.split_once(" => ").context("no words of our own")?;
            Kind::Says(recorded.to_string(), own.to_string())
        }
        Some(("waits", _)) => Kind::Waits,
        _ => bail!("unknown difference {what:?}"),
    };
    Ok(Difference { method, kind })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_settled_only_with_the_words_meant_for_it() {
        let line = "add\tsays It answered 404. => It is gone.\twhy";
        let accepted = Accepted(vec![difference(line).unwrap()]);
        let settled = |recorded: &str, own: &str| {
            let expected = json!({ "message": recorded });
            let mut answer = json!({ "message": own });
            accepted.settle_message("add", &expected, &mut answer);
            answer == expected
        };
        assert!(settled("It answered 404.", "It is gone."));
        assert!(!settled("It answered 404.", "It is somewhere."));
        assert!(!settled("It answered 500.", "It is gone."));
    }

    #[test]
    fn only_the_named_keys_and_local_items_with_a_reason_are_settled() {
        let lines = ["list\tdiffers a name\twhy", "list\tnot ready\twhy"];
        let accepted = Accepted(lines.map(|line| difference(line).unwrap()).into());
        let expected = json!([
            {"id": "a", "name": "A", "size": 1},
            {"id": "b", "name": "B", "ready": true, "local": true},
            {"id": "c", "name": "C", "ready": true},
        ]);
        let settled = |mut answer: Value| {
            accepted.settle_items("list", &expected, &mut answer);
            answer == expected
        };
        let with = |at: usize, key: &str, value: Value| {
            let mut answer = expected.clone();
            answer[at][key] = value;
            answer
        };
        assert!(settled(with(0, "name", json!("Other"))));
        assert!(!settled(with(0, "size", json!(2))));
        assert!(!settled(with(1, "name", json!("Other"))));
        let not_ready = |at: usize, why: &str| {
            let mut answer = with(at, "ready", json!(false));
            answer[at]["needs"] = json!(why);
            answer
        };
        assert!(settled(not_ready(1, "A program that isn't here")));
        assert!(!settled(not_ready(1, "")));
        assert!(!settled(not_ready(2, "A program that isn't here")));
    }
}

//! What the critic answered: one JSON object, read as far as it goes.

use std::collections::HashMap;

use indexmap::IndexMap;
use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::round;

use crate::js::{head, patterns_in_any_case};
use crate::plan::{CATEGORIES, Rubric};

const MOST_BLOCKERS: usize = 12;
const MOST_DEFECTS: usize = 6;
/// The best score of a category without a frame named as evidence. It can't pass.
const WITHOUT_EVIDENCE: f64 = 7.0;
const KINDS: [&str; 12] = [
    "placeholder",
    "missing-asset",
    "font",
    "overflow",
    "illegible",
    "brand-colour",
    "invented",
    "blank",
    "off-centre",
    "unverified-fix",
    "sound",
    "other",
];

patterns_in_any_case! {
    NAMES_A_FRAME = r"\b(f|frame|frames)\s*\d+|\d+(\.\d+)?\s*s\b";
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub kind: Option<String>,
    pub what: String,
    pub at: Option<f64>,
    pub fix: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub scores: HashMap<&'static str, f64>,
    pub evidence: IndexMap<String, String>,
    pub blockers: Vec<Finding>,
    pub defects: Vec<Finding>,
    /// By the id of the finding: whether the fix is seen, and what is seen instead.
    pub fixes: HashMap<String, (bool, Option<String>)>,
    pub summary: String,
}

/// Refused when a category that counts has no score.
pub fn read(text: &str, rubric: &Rubric) -> Result<Said, String> {
    let value = object_in(text).ok_or("its answer wasn't the JSON it was asked for")?;
    let mut said = Said {
        summary: words(&value["summary"], 600).unwrap_or_default(),
        ..Said::default()
    };
    for category in CATEGORIES {
        let scored = &value["scores"][category];
        let Some(score) = scored["score"].as_f64().or(scored.as_f64()) else {
            if rubric.bar(category).is_some() {
                return Err(format!("it gave no score for {category}"));
            }
            continue;
        };
        if rubric.bar(category).is_none() {
            continue;
        }
        let evidence = words(&scored["evidence"], 600).unwrap_or_default();
        let most = match NAMES_A_FRAME.is_match(&evidence) {
            true => 10.0,
            false => WITHOUT_EVIDENCE,
        };
        let score = (round(score * 10.0) / 10.0).clamp(0.0, most);
        said.scores.insert(category, score);
        said.evidence.insert(category.to_string(), evidence);
    }
    said.blockers = findings(&value["blockers"], MOST_BLOCKERS);
    for blocker in &mut said.blockers {
        let known = blocker.kind.take().filter(|kind| KINDS.contains(&&**kind));
        blocker.kind = Some(known.unwrap_or_else(|| "other".to_string()));
    }
    said.defects = findings(&value["defects"], MOST_DEFECTS);
    for fix in value["fixes"].as_array().into_iter().flatten() {
        if let Some(defect) = words(&fix["defect"], 20) {
            let seen = (fix["verified"] == true, words(&fix["note"], 300));
            said.fixes.insert(defect, seen);
        }
    }
    Ok(said)
}

fn findings(list: &Value, most: usize) -> Vec<Finding> {
    let list = list.as_array().into_iter().flatten();
    let findings = list.filter_map(|it| {
        Some(Finding {
            what: words(&it["what"], 600)?,
            kind: words(&it["kind"], 40),
            at: it["at"]
                .as_f64()
                .map(|at| (round(at * 100.0) / 100.0).max(0.0)),
            fix: words(&it["fix"], 400),
        })
    });
    findings.take(most).collect()
}

fn words(value: &Value, length: usize) -> Option<String> {
    let text = value.as_str()?.split_whitespace().collect::<Vec<_>>();
    Some(head(&text.join(" "), length)).filter(|text| !text.is_empty())
}

/// The first whole object of the text, which may stand in a code block or between sentences.
fn object_in(text: &str) -> Option<Value> {
    let starts = text.match_indices('{').map(|(place, _)| place);
    starts.take(20).find_map(|start| {
        let whole = end_of(&text[start..]).map(|end| &text[start..start + end])?;
        json::parse(whole)
            .ok()
            .filter(|value| value["scores"].is_object())
    })
}

fn end_of(text: &str) -> Option<usize> {
    let (mut depth, mut in_text, mut is_escaped) = (0usize, false, false);
    for (place, letter) in text.char_indices() {
        match letter {
            _ if is_escaped => is_escaped = false,
            '\\' if in_text => is_escaped = true,
            '"' => in_text = !in_text,
            '{' if !in_text => depth += 1,
            '}' if !in_text => {
                depth -= 1;
                if depth == 0 {
                    return Some(place + 1);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_between_sentences_is_read_and_a_score_needs_a_frame() {
        let rubric = Rubric::of(None, &[], false, "");
        let scores = r#""hook":{"score":9,"evidence":"f 0 to f 30"},"readability":{"score":9,"evidence":"looks fine"},"motion":{"score":8,"evidence":"1.5 s"},"variety":{"score":8,"evidence":"f 3"},"sound":{"score":8,"evidence":"f 3"}"#;
        let text = format!(
            "Here {{it}} is:\n```json\n{{\"scores\":{{{scores}}},\"blockers\":[{{\"kind\":\"ugly\",\"what\":\"a }} brace\",\"at\":1.234}}],\"summary\":\"One.\"}}\n```"
        );
        let said = read(&text, &rubric).unwrap();
        assert_eq!(
            (said.scores["hook"], said.scores["readability"]),
            (9.0, 7.0)
        );
        let blocker = &said.blockers[0];
        assert_eq!(
            (blocker.kind.as_deref(), blocker.at),
            (Some("other"), Some(1.23))
        );
        assert!(
            read("{\"scores\":{}}", &rubric)
                .unwrap_err()
                .contains("hook")
        );
        assert!(read("I can't.", &rubric).is_err());
    }
}

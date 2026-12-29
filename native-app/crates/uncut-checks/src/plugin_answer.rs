//! What a plugin's own program found.

use serde_json::Value;
use uncut_compat::json::parse;
use uncut_compat::text::trim;

use crate::check::{Check, Finding, Severity};
use crate::plugin::{PluginRule, RuleSpec};
use crate::text::first_units;

const MOST_FINDINGS: usize = 100;
const MOST_ITEMS: usize = 20;
const LONGEST_MESSAGE: usize = 300;
const LONGEST_KEY: usize = 80;
const LONGEST_ERROR: usize = 200;

/// The answer of a plugin's `check` tool.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginAnswer {
    pub is_error: bool,
    /// Of its first text.
    pub text: String,
    /// Its structured content. The text is read when there is none.
    pub structured: Option<Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginFindings {
    pub checks: Vec<Check>,
    /// Why findings are left out.
    pub notes: Vec<String>,
}

/// Reads `{findings: [{rule, message, severity?, itemIds?, frame?, hint?, key?}]}`, or the bare
/// list. Only findings of the plugin's own `Process` rules count, and none brings a fix.
pub fn plugin_findings(
    plugin: &str,
    rules: &[PluginRule],
    answer: &PluginAnswer,
) -> PluginFindings {
    match findings_in(answer) {
        Ok(findings) => {
            let checks = findings.iter().take(MOST_FINDINGS).enumerate();
            PluginFindings {
                checks: checks
                    .filter_map(|(index, finding)| check_of(rules, finding, index))
                    .collect(),
                notes: Vec::new(),
            }
        }
        Err(problem) => PluginFindings {
            checks: Vec::new(),
            notes: vec![format!("{plugin}'s own checks {problem}")],
        },
    }
}

fn findings_in(answer: &PluginAnswer) -> Result<Vec<Value>, String> {
    if answer.is_error {
        let reason = first_units(&answer.text, LONGEST_ERROR);
        return Err(format!("are left out this time: {reason}"));
    }
    let data = match &answer.structured {
        Some(data) => data.clone(),
        None => parse(&answer.text).map_err(|_| {
            "answered something that isn't JSON findings, so they're left out.".to_owned()
        })?,
    };
    let list = match data {
        Value::Object(mut data) => data.shift_remove("findings"),
        data => Some(data),
    };
    match list {
        Some(Value::Array(findings)) => Ok(findings),
        _ => Err("didn't return a findings list, so they're left out.".to_owned()),
    }
}

fn check_of(rules: &[PluginRule], finding: &Value, index: usize) -> Option<Check> {
    let id = finding["rule"].as_str()?;
    let mut own = rules.iter().rev();
    let rule = own.find(|rule| rule.id == id && rule.spec == RuleSpec::Process)?;
    let message = words(&finding["message"], LONGEST_MESSAGE)?;
    let key = words(&finding["key"], LONGEST_KEY).unwrap_or_else(|| index.to_string());
    let severity = finding["severity"].as_str().and_then(Severity::parse);
    let items = finding["itemIds"].as_array().into_iter().flatten();
    let items: Vec<_> = items
        .filter_map(|id| Some(id.as_str()?.to_owned()))
        .take(MOST_ITEMS)
        .collect();
    let frame = finding["frame"].as_f64();
    let own_hint = rule.hint.clone().filter(|hint| !hint.is_empty());
    Some(Check {
        rule: rule.id.clone(),
        severity: severity.unwrap_or(rule.severity),
        finding: Finding {
            items: (!items.is_empty()).then_some(items),
            frame: frame.filter(|frame| frame.fract() == 0.0 && *frame >= 0.0),
            hint: words(&finding["hint"], LONGEST_MESSAGE).or(own_hint),
            ..Finding::new(format!("{}:{key}", rule.id), message)
        },
    })
}

/// A text without the white space around it, cut to a length. None for an empty one.
fn words(value: &Value, longest: usize) -> Option<String> {
    let text = trim(value.as_str()?);
    (!text.is_empty()).then(|| first_units(text, longest))
}

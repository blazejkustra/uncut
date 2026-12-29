use serde::{Deserialize, Serialize};
use uncut_model::{Id, Op};

use crate::methods::model_list;

/// What the rules of taste, those of plugins too, found in the open project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectChecks {
    pub revision: i64,
    /// Errors first, then warnings and notes, each by time.
    pub checks: Vec<CheckFinding>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckFinding {
    pub rule: String,
    pub severity: CheckSeverity,
    /// One plain sentence.
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<CheckFix>,
    /// What to do by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckSeverity {
    /// It is drawn wrong, whatever the taste.
    Error,
    Warn,
    Info,
}

/// One edit, for the revision that was checked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckFix {
    pub summary: String,
    #[serde(with = "model_list")]
    pub ops: Vec<Op>,
}

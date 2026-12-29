use std::collections::HashMap;

use serde_json::Value;
use uncut_compat::json::{self, Object};
use uncut_compat::number;

use super::{
    ArrayRules, Condition, JsonType, Node, NodeId, NumberRules, ObjectRules, OtherProperties, Path,
    Schema, StringRules, UniqueItems,
};

/// One failed keyword, as ajv reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// A JSON pointer, empty for the whole value.
    pub path: String,
    pub message: String,
    pub detail: IssueDetail,
}

/// What ajv leaves out of the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IssueDetail {
    None,
    /// The values an enum takes, as JSON.
    AllowedValues(String),
    AdditionalProperty(String),
    UnevaluatedProperty(String),
}

impl Schema {
    /// Everything wrong with the value, in ajv's order.
    pub fn issues(&self, value: &Value) -> Vec<Issue> {
        if self.count_failures(value) == 0 {
            return Vec::new();
        }
        let mut run = Run::new(self, Some(Vec::new()));
        run.check(self.root, value, &Path::Root, None);
        run.issues.unwrap_or_default()
    }

    pub fn is_valid(&self, value: &Value) -> bool {
        self.count_failures(value) == 0
    }

    fn count_failures(&self, value: &Value) -> usize {
        let mut run = Run::new(self, None);
        run.check(self.root, value, &Path::Root, None);
        run.failures
    }
}

/// The properties some keyword has looked at, for `unevaluatedProperties`.
#[derive(Default)]
struct Evaluated<'s> {
    all: bool,
    names: Vec<&'s str>,
}

impl JsonType {
    fn keyword_group(self) -> u8 {
        match self {
            Self::Null | Self::Boolean => 0,
            Self::Integer | Self::Number => 1,
            Self::String => 2,
            Self::Array => 3,
            Self::Object => 4,
        }
    }
}

impl<'s> Evaluated<'s> {
    fn has(&self, key: &str) -> bool {
        self.all || self.names.contains(&key)
    }

    fn merge(&mut self, other: Evaluated<'s>) {
        self.all |= other.all;
        self.names.extend(other.names);
    }
}

struct Run<'s> {
    schema: &'s Schema,
    failures: usize,
    /// None when only the number of failures matters.
    issues: Option<Vec<Issue>>,
}

type Track<'t, 's> = Option<&'t mut Evaluated<'s>>;

impl<'s> Run<'s> {
    fn new(schema: &'s Schema, issues: Option<Vec<Issue>>) -> Self {
        Self {
            schema,
            failures: 0,
            issues,
        }
    }

    fn fail(&mut self, path: &Path, message: impl FnOnce() -> String) {
        self.fail_with(path, message, || IssueDetail::None);
    }

    fn fail_with(
        &mut self,
        path: &Path,
        message: impl FnOnce() -> String,
        detail: impl FnOnce() -> IssueDetail,
    ) {
        self.failures += 1;
        if let Some(issues) = &mut self.issues {
            issues.push(Issue {
                path: path.render(),
                message: message(),
                detail: detail(),
            });
        }
    }

    fn forget_since(&mut self, failures: usize) {
        self.failures = failures;
        if let Some(issues) = &mut self.issues {
            issues.truncate(failures);
        }
    }

    /// Whether the value passes. Properties go to `track` whether it does or not, as in ajv.
    fn check(&mut self, id: NodeId, value: &Value, path: &Path, track: Track<'_, 's>) -> bool {
        let before = self.failures;
        let schema = self.schema;
        let node = &schema.nodes[id];
        let mut unevaluated = Evaluated::default();
        let track = match track {
            None if node.object.unevaluated.is_some() => Some(&mut unevaluated),
            given => given,
        };
        self.check_node(node, value, path, track);
        self.failures == before
    }

    /// Like `check`, with the properties it looked at only when the value passes.
    fn check_branch(
        &mut self,
        id: NodeId,
        value: &Value,
        path: &Path,
        is_tracked: bool,
    ) -> Option<Evaluated<'s>> {
        let mut evaluated = Evaluated::default();
        let track = is_tracked.then_some(&mut evaluated);
        self.check(id, value, path, track).then_some(evaluated)
    }

    fn check_node(&mut self, node: &'s Node, value: &Value, path: &Path, mut track: Track<'_, 's>) {
        if node.checks_type_first && !node.types.iter().any(|known| known.holds(value)) {
            self.fail_type(node, path);
        }
        self.check_general(node, value, path, &mut track);
        let is_type_wrong =
            !node.checks_type_first && node.types.iter().any(|known| !known.holds(value));
        let type_comes_first =
            node.types.first().map(|known| known.keyword_group()) < Some(keyword_group_of(value));
        if is_type_wrong && type_comes_first {
            self.fail_type(node, path);
        }
        match value {
            Value::Number(number) => {
                self.check_number(&node.number, number.as_f64().unwrap_or(f64::NAN), path);
            }
            Value::String(text) => self.check_string(&node.string, text, path),
            Value::Array(items) => self.check_array(&node.array, items, path),
            Value::Object(object) => self.check_object(&node.object, object, path, &mut track),
            Value::Null | Value::Bool(_) => {}
        }
        if is_type_wrong && !type_comes_first {
            self.fail_type(node, path);
        }
    }

    fn fail_type(&mut self, node: &Node, path: &Path) {
        self.fail(path, || format!("must be {}", node.type_names));
    }

    fn check_general(
        &mut self,
        node: &'s Node,
        value: &Value,
        path: &Path,
        track: &mut Track<'_, 's>,
    ) {
        if let Some(reference) = node.reference {
            self.check(reference, value, path, track.as_deref_mut());
        }
        if let Some(constant) = &node.constant
            && !json::equal(constant, value)
        {
            self.fail(path, || "must be equal to constant".to_string());
        }
        if let Some(allowed) = &node.allowed
            && !allowed.values.iter().any(|known| json::equal(known, value))
        {
            self.fail_with(
                path,
                || "must be equal to one of the allowed values".to_string(),
                || IssueDetail::AllowedValues(allowed.listed.clone()),
            );
        }
        if let Some(not) = node.not {
            self.check_not(not, value, path);
        }
        if let Some(branches) = &node.any_of {
            self.check_any_of(branches, value, path, track);
        }
        if let Some(branches) = &node.one_of {
            self.check_one_of(branches, value, path, track);
        }
        for part in &node.all_of {
            self.check(*part, value, path, track.as_deref_mut());
        }
        if let Some(condition) = &node.condition {
            self.check_condition(condition, value, path, track);
        }
    }

    fn check_not(&mut self, not: NodeId, value: &Value, path: &Path) {
        let before = self.failures;
        let matches = self.check(not, value, path, None);
        self.forget_since(before);
        if matches {
            self.fail(path, || "must NOT be valid".to_string());
        }
    }

    fn check_any_of(
        &mut self,
        branches: &[NodeId],
        value: &Value,
        path: &Path,
        track: &mut Track<'_, 's>,
    ) {
        let before = self.failures;
        let mut matches = false;
        for branch in branches {
            if let Some(evaluated) = self.check_branch(*branch, value, path, track.is_some()) {
                matches = true;
                merge(track, evaluated);
            }
        }
        if matches {
            self.forget_since(before);
        } else {
            self.fail(path, || "must match a schema in anyOf".to_string());
        }
    }

    /// ajv stops at the second branch that matches: the later ones add no messages.
    fn check_one_of(
        &mut self,
        branches: &[NodeId],
        value: &Value,
        path: &Path,
        track: &mut Track<'_, 's>,
    ) {
        let before = self.failures;
        let mut matches_one = false;
        for branch in branches {
            let Some(evaluated) = self.check_branch(*branch, value, path, track.is_some()) else {
                continue;
            };
            if matches_one {
                matches_one = false;
                break;
            }
            matches_one = true;
            merge(track, evaluated);
        }
        if matches_one {
            self.forget_since(before);
        } else {
            self.fail(path, || {
                "must match exactly one schema in oneOf".to_string()
            });
        }
    }

    fn check_condition(
        &mut self,
        condition: &Condition,
        value: &Value,
        path: &Path,
        track: &mut Track<'_, 's>,
    ) {
        if condition.then.is_none() && condition.otherwise.is_none() {
            return;
        }
        let before = self.failures;
        let holds = self.check(condition.test, value, path, track.as_deref_mut());
        self.forget_since(before);
        let (clause, name) = if holds {
            (condition.then, "then")
        } else {
            (condition.otherwise, "else")
        };
        let Some(clause) = clause else { return };
        match self.check_branch(clause, value, path, track.is_some()) {
            Some(evaluated) => merge(track, evaluated),
            None => self.fail(path, || format!("must match \"{name}\" schema")),
        }
    }

    fn check_number(&mut self, rules: &NumberRules, value: f64, path: &Path) {
        let limits = [
            (
                rules.maximum,
                "<=",
                rules.maximum.is_some_and(|limit| value > limit),
            ),
            (
                rules.minimum,
                ">=",
                rules.minimum.is_some_and(|limit| value < limit),
            ),
            (
                rules.exclusive_maximum,
                "<",
                rules.exclusive_maximum.is_some_and(|limit| value >= limit),
            ),
            (
                rules.exclusive_minimum,
                ">",
                rules.exclusive_minimum.is_some_and(|limit| value <= limit),
            ),
        ];
        for (limit, comparison, is_broken) in limits {
            if let Some(limit) = limit
                && is_broken
            {
                self.fail(path, || {
                    format!("must be {comparison} {}", number::to_text(limit))
                });
            }
        }
    }

    fn check_string(&mut self, rules: &StringRules, text: &str, path: &Path) {
        if rules.max_length.is_some() || rules.min_length.is_some() {
            let length = text.chars().count();
            self.check_size(
                length,
                rules.max_length,
                rules.min_length,
                "characters",
                path,
            );
        }
        if let Some(pattern) = &rules.pattern
            && !pattern.regex.is_match(text)
        {
            self.fail(path, || {
                format!("must match pattern \"{}\"", pattern.source)
            });
        }
    }

    fn check_size(
        &mut self,
        size: usize,
        most: Option<f64>,
        least: Option<f64>,
        what: &str,
        path: &Path,
    ) {
        if let Some(most) = most
            && size as f64 > most
        {
            let most = number::to_text(most);
            self.fail(path, || format!("must NOT have more than {most} {what}"));
        }
        if let Some(least) = least
            && (size as f64) < least
        {
            let least = number::to_text(least);
            self.fail(path, || format!("must NOT have fewer than {least} {what}"));
        }
    }

    fn check_array(&mut self, rules: &ArrayRules, items: &[Value], path: &Path) {
        self.check_size(items.len(), rules.max_items, rules.min_items, "items", path);
        if let Some(schema) = rules.items {
            for (index, item) in items.iter().enumerate() {
                self.check(schema, item, &Path::Index(path, index), None);
            }
        }
        let same = match &rules.unique {
            None => None,
            Some(UniqueItems::ByPairs) => find_equal_pair(items),
            Some(UniqueItems::BySimpleTypes(types)) => find_repeated(items, types),
        };
        if let Some((one, other)) = same {
            self.fail(path, || {
                format!("must NOT have duplicate items (items ## {one} and {other} are identical)")
            });
        }
    }

    fn check_object(
        &mut self,
        rules: &'s ObjectRules,
        object: &Object,
        path: &Path,
        track: &mut Track<'_, 's>,
    ) {
        self.check_size(
            object.len(),
            rules.max_properties,
            rules.min_properties,
            "properties",
            path,
        );
        for key in rules
            .required
            .iter()
            .filter(|key| !object.contains_key(*key))
        {
            self.fail(path, || format!("must have required property '{key}'"));
        }
        if let Some(schema) = rules.property_names {
            self.check_property_names(schema, object, path);
        }
        if let Some(rule) = rules.additional {
            let is_named = |key: &str| rules.properties.iter().any(|(name, _)| name == key);
            self.check_others(
                rule,
                object,
                path,
                is_named,
                (
                    "must NOT have additional properties",
                    IssueDetail::AdditionalProperty,
                ),
            );
        }
        for (key, schema) in &rules.properties {
            if let Some(value) = object.get(key) {
                self.check(*schema, value, &Path::Key(path, key), None);
            }
        }
        self.check_dependent_required(&rules.dependent_required, object, path);
        let Some(track) = track.as_deref_mut() else {
            return;
        };
        track.all |= rules.additional.is_some();
        track
            .names
            .extend(rules.properties.iter().map(|(name, _)| name.as_str()));
        if let Some(rule) = rules.unevaluated {
            self.check_others(
                rule,
                object,
                path,
                |key| track.has(key),
                (
                    "must NOT have unevaluated properties",
                    IssueDetail::UnevaluatedProperty,
                ),
            );
            track.all = true;
        }
    }

    fn check_property_names(&mut self, schema: NodeId, object: &Object, path: &Path) {
        for key in object.keys() {
            if !self.check(schema, &Value::from(key.as_str()), path, None) {
                self.fail(path, || "property name must be valid".to_string());
            }
        }
    }

    fn check_others(
        &mut self,
        rule: OtherProperties,
        object: &Object,
        path: &Path,
        is_known: impl Fn(&str) -> bool,
        (message, detail): (&str, fn(String) -> IssueDetail),
    ) {
        for (key, value) in object.iter().filter(|(key, _)| !is_known(key)) {
            match rule {
                OtherProperties::Refused => {
                    self.fail_with(path, || message.to_string(), || detail(key.clone()));
                }
                OtherProperties::Checked(schema) => {
                    self.check(schema, value, &Path::Key(path, key), None);
                }
            }
        }
    }

    fn check_dependent_required(
        &mut self,
        dependencies: &[(String, Vec<String>)],
        object: &Object,
        path: &Path,
    ) {
        for (key, needs) in dependencies {
            if !object.contains_key(key) {
                continue;
            }
            for _missing in needs.iter().filter(|need| !object.contains_key(*need)) {
                self.fail(path, || {
                    let noun = if needs.len() == 1 {
                        "property"
                    } else {
                        "properties"
                    };
                    let needs = needs.join(", ");
                    format!("must have {noun} {needs} when property {key} is present")
                });
            }
        }
    }
}

/// ajv checks the keywords of numbers, then of texts, lists and objects.
fn keyword_group_of(value: &Value) -> u8 {
    match value {
        Value::Null | Value::Bool(_) => 0,
        Value::Number(_) => 1,
        Value::String(_) => 2,
        Value::Array(_) => 3,
        Value::Object(_) => 4,
    }
}

fn merge<'s>(track: &mut Track<'_, 's>, evaluated: Evaluated<'s>) {
    if let Some(track) = track.as_deref_mut() {
        track.merge(evaluated);
    }
}

fn find_equal_pair(items: &[Value]) -> Option<(usize, usize)> {
    (0..items.len()).rev().find_map(|later| {
        (0..later)
            .rev()
            .find(|earlier| json::equal(&items[later], &items[*earlier]))
            .map(|earlier| (earlier, later))
    })
}

fn find_repeated(items: &[Value], types: &[JsonType]) -> Option<(usize, usize)> {
    let mut seen = HashMap::new();
    for (index, item) in items.iter().enumerate().rev() {
        if !types.iter().any(|known| known.holds(item)) {
            continue;
        }
        if let Some(later) = seen.insert(json::stringify(item), index) {
            return Some((later, index));
        }
    }
    None
}

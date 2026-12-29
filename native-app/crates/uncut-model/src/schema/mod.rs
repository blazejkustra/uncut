//! JSON Schema with the messages, order and paths of ajv 8 with `allErrors`.
//!
//! It covers the keywords the schemas in `spec/schema` and the module manifests use. Any other
//! keyword is an error when the schema is compiled.

mod compile;
mod evaluate;

use std::fmt::Write;

use serde_json::Value;
use uncut_compat::pattern::Regex;

pub use compile::SchemaError;
pub use evaluate::{Issue, IssueDetail};

/// A compiled schema.
#[derive(Debug)]
pub struct Schema {
    nodes: Vec<Node>,
    root: NodeId,
}

type NodeId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JsonType {
    Null,
    Boolean,
    Integer,
    Number,
    String,
    Array,
    Object,
}

impl JsonType {
    const ALL: [Self; 7] = [
        Self::Null,
        Self::Boolean,
        Self::Integer,
        Self::Number,
        Self::String,
        Self::Array,
        Self::Object,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Boolean => "boolean",
            Self::Integer => "integer",
            Self::Number => "number",
            Self::String => "string",
            Self::Array => "array",
            Self::Object => "object",
        }
    }

    fn holds(self, value: &Value) -> bool {
        match self {
            Self::Null => value.is_null(),
            Self::Boolean => value.is_boolean(),
            Self::Integer => value.as_f64().is_some_and(|number| number.fract() == 0.0),
            Self::Number => value.is_number(),
            Self::String => value.is_string(),
            Self::Array => value.is_array(),
            Self::Object => value.is_object(),
        }
    }
}

#[derive(Debug, Default)]
struct Node {
    types: Vec<JsonType>,
    /// The list of types as the message gives it.
    type_names: String,
    /// Types are checked before every other keyword. Otherwise the check comes with the keywords
    /// of the one type.
    checks_type_first: bool,
    reference: Option<NodeId>,
    constant: Option<Value>,
    allowed: Option<AllowedValues>,
    not: Option<NodeId>,
    any_of: Option<Vec<NodeId>>,
    one_of: Option<Vec<NodeId>>,
    all_of: Vec<NodeId>,
    condition: Option<Condition>,
    number: NumberRules,
    string: StringRules,
    array: ArrayRules,
    object: ObjectRules,
}

#[derive(Debug)]
struct AllowedValues {
    values: Vec<Value>,
    /// The values as JSON, for the message.
    listed: String,
}

#[derive(Debug)]
struct Condition {
    test: NodeId,
    then: Option<NodeId>,
    otherwise: Option<NodeId>,
}

#[derive(Debug, Default)]
struct NumberRules {
    maximum: Option<f64>,
    minimum: Option<f64>,
    exclusive_maximum: Option<f64>,
    exclusive_minimum: Option<f64>,
}

#[derive(Debug, Default)]
struct StringRules {
    max_length: Option<f64>,
    min_length: Option<f64>,
    pattern: Option<Pattern>,
}

#[derive(Debug)]
struct Pattern {
    source: String,
    regex: Regex,
}

#[derive(Debug, Default)]
struct ArrayRules {
    max_items: Option<f64>,
    min_items: Option<f64>,
    items: Option<NodeId>,
    unique: Option<UniqueItems>,
}

/// How ajv looks for two equal items, which decides the pair it names.
#[derive(Debug)]
enum UniqueItems {
    /// Every pair, from the end.
    ByPairs,
    /// Items of these simple types only, each against the later ones.
    BySimpleTypes(Vec<JsonType>),
}

#[derive(Debug, Default)]
struct ObjectRules {
    max_properties: Option<f64>,
    min_properties: Option<f64>,
    required: Vec<String>,
    property_names: Option<NodeId>,
    additional: Option<OtherProperties>,
    properties: Vec<(String, NodeId)>,
    dependent_required: Vec<(String, Vec<String>)>,
    unevaluated: Option<OtherProperties>,
}

/// What a schema says about the properties it doesn't name.
#[derive(Clone, Copy, Debug)]
enum OtherProperties {
    Refused,
    Checked(NodeId),
}

/// Where in the value a check is.
#[derive(Clone, Copy)]
enum Path<'a> {
    Root,
    Key(&'a Path<'a>, &'a str),
    Index(&'a Path<'a>, usize),
}

impl Path<'_> {
    fn render(&self) -> String {
        let mut text = String::new();
        self.write(&mut text);
        text
    }

    fn write(&self, text: &mut String) {
        match self {
            Self::Root => {}
            Self::Key(parent, key) => {
                parent.write(text);
                text.push('/');
                text.push_str(&escape_key(key));
            }
            Self::Index(parent, index) => {
                parent.write(text);
                let _ = write!(text, "/{index}");
            }
        }
    }
}

fn escape_key(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

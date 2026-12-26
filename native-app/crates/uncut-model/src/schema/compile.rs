use std::collections::HashMap;

use serde_json::Value;
use uncut_compat::json::{self, Object};
use uncut_compat::pattern::{self, PatternError};

use super::{
    AllowedValues, ArrayRules, Condition, JsonType, Node, NodeId, NumberRules, ObjectRules,
    OtherProperties, Pattern, Schema, StringRules, UniqueItems, escape_key,
};

const ANNOTATIONS: [&str; 10] = [
    "$defs",
    "$id",
    "$schema",
    "default",
    "deprecated",
    "description",
    "examples",
    "readOnly",
    "title",
    "writeOnly",
];
const EXTENSION_PREFIX: &str = "x-";

const GENERAL_KEYWORDS: [&str; 11] = [
    "$ref", "allOf", "anyOf", "const", "else", "enum", "if", "not", "oneOf", "then", "type",
];
const NUMBER_KEYWORDS: [&str; 4] = ["exclusiveMaximum", "exclusiveMinimum", "maximum", "minimum"];
const STRING_KEYWORDS: [&str; 3] = ["maxLength", "minLength", "pattern"];
const ARRAY_KEYWORDS: [&str; 4] = ["items", "maxItems", "minItems", "uniqueItems"];
const OBJECT_KEYWORDS: [&str; 8] = [
    "additionalProperties",
    "dependentRequired",
    "maxProperties",
    "minProperties",
    "properties",
    "propertyNames",
    "required",
    "unevaluatedProperties",
];

/// A schema this evaluator can't follow.
#[derive(Debug, thiserror::Error)]
#[error("schema at {at}: {reason}")]
pub struct SchemaError {
    at: String,
    #[source]
    reason: Reason,
}

#[derive(Debug, thiserror::Error)]
enum Reason {
    #[error("unknown keyword {0:?}")]
    UnknownKeyword(String),
    #[error("expected {0}")]
    WrongValue(&'static str),
    #[error("{0:?} leads nowhere in this schema")]
    UnresolvedReference(String),
    #[error(transparent)]
    Pattern(#[from] PatternError),
}

impl Schema {
    /// Compiles a whole schema.
    pub fn compile(document: &Value) -> Result<Self, SchemaError> {
        Self::compile_part(document, "")
    }

    /// Compiles the part of a schema at a JSON pointer, with references into the whole.
    pub fn compile_part(document: &Value, pointer: &str) -> Result<Self, SchemaError> {
        let mut compiler = Compiler {
            document,
            nodes: Vec::new(),
            compiled: HashMap::new(),
        };
        let root = compiler.reference(&format!("#{pointer}"), pointer)?;
        let nodes = compiler
            .nodes
            .into_iter()
            .map(|node| node.expect("every reserved node is filled before its parent"))
            .collect();
        Ok(Self { nodes, root })
    }
}

struct Compiler<'a> {
    document: &'a Value,
    nodes: Vec<Option<Node>>,
    compiled: HashMap<String, NodeId>,
}

type Compiled<T> = Result<T, SchemaError>;

impl Compiler<'_> {
    fn reference(&mut self, reference: &str, at: &str) -> Compiled<NodeId> {
        let unresolved = || fail(at, Reason::UnresolvedReference(reference.to_string()));
        let pointer = reference.strip_prefix('#').ok_or_else(unresolved)?;
        if let Some(id) = self.compiled.get(pointer) {
            return Ok(*id);
        }
        let schema = self.document.pointer(pointer).ok_or_else(unresolved)?;
        self.schema(schema, pointer)
    }

    fn schema(&mut self, schema: &Value, at: &str) -> Compiled<NodeId> {
        let id = self.nodes.len();
        self.nodes.push(None);
        self.compiled.insert(at.to_string(), id);
        let node = match schema {
            Value::Bool(true) => Node::default(),
            Value::Object(schema) => self.node(schema, at)?,
            _ => return Err(fail(at, Reason::WrongValue("an object or true"))),
        };
        self.nodes[id] = Some(node);
        Ok(id)
    }

    fn node(&mut self, schema: &Object, at: &str) -> Compiled<Node> {
        refuse_unknown_keywords(schema, at)?;
        let types = types(schema, at)?;
        Ok(Node {
            type_names: names(&types),
            checks_type_first: checks_type_first(&types, schema),
            types,
            reference: self.reference_of(schema, at)?,
            constant: schema.get("const").cloned(),
            allowed: allowed(schema, at)?,
            not: self.child(schema, "not", at)?,
            any_of: self.branches(schema, "anyOf", at)?,
            one_of: self.branches(schema, "oneOf", at)?,
            all_of: self.branches(schema, "allOf", at)?.unwrap_or_default(),
            condition: self.condition(schema, at)?,
            number: number_rules(schema, at)?,
            string: string_rules(schema, at)?,
            array: self.array_rules(schema, at)?,
            object: self.object_rules(schema, at)?,
        })
    }

    fn reference_of(&mut self, schema: &Object, at: &str) -> Compiled<Option<NodeId>> {
        let Some(reference) = schema.get("$ref") else {
            return Ok(None);
        };
        let at = below(at, "$ref");
        self.reference(text(reference, &at)?, &at).map(Some)
    }

    fn child(&mut self, schema: &Object, keyword: &str, at: &str) -> Compiled<Option<NodeId>> {
        schema
            .get(keyword)
            .map(|child| self.schema(child, &below(at, keyword)))
            .transpose()
    }

    fn branches(
        &mut self,
        schema: &Object,
        keyword: &str,
        at: &str,
    ) -> Compiled<Option<Vec<NodeId>>> {
        let Some(branches) = schema.get(keyword) else {
            return Ok(None);
        };
        let at = below(at, keyword);
        list(branches, &at)?
            .iter()
            .enumerate()
            .map(|(index, branch)| self.schema(branch, &below(&at, &index.to_string())))
            .collect::<Compiled<_>>()
            .map(Some)
    }

    fn condition(&mut self, schema: &Object, at: &str) -> Compiled<Option<Condition>> {
        let test = self.child(schema, "if", at)?;
        let then = self.child(schema, "then", at)?;
        let otherwise = self.child(schema, "else", at)?;
        Ok(test.map(|test| Condition {
            test,
            then,
            otherwise,
        }))
    }

    fn array_rules(&mut self, schema: &Object, at: &str) -> Compiled<ArrayRules> {
        Ok(ArrayRules {
            max_items: limit(schema, "maxItems", at)?,
            min_items: limit(schema, "minItems", at)?,
            items: self.child(schema, "items", at)?,
            unique: unique_items(schema, at)?,
        })
    }

    fn object_rules(&mut self, schema: &Object, at: &str) -> Compiled<ObjectRules> {
        Ok(ObjectRules {
            max_properties: limit(schema, "maxProperties", at)?,
            min_properties: limit(schema, "minProperties", at)?,
            required: match schema.get("required") {
                Some(required) => texts(required, &below(at, "required"))?,
                None => Vec::new(),
            },
            property_names: self.child(schema, "propertyNames", at)?,
            additional: self.other_properties(schema, "additionalProperties", at)?,
            properties: self.properties(schema, at)?,
            dependent_required: dependent_required(schema, at)?,
            unevaluated: self.other_properties(schema, "unevaluatedProperties", at)?,
        })
    }

    fn properties(&mut self, schema: &Object, at: &str) -> Compiled<Vec<(String, NodeId)>> {
        let Some(properties) = schema.get("properties") else {
            return Ok(Vec::new());
        };
        let at = below(at, "properties");
        object(properties, &at)?
            .iter()
            .map(|(key, property)| Ok((key.clone(), self.schema(property, &below(&at, key))?)))
            .collect()
    }

    fn other_properties(
        &mut self,
        schema: &Object,
        keyword: &str,
        at: &str,
    ) -> Compiled<Option<OtherProperties>> {
        if schema.get(keyword) == Some(&Value::Bool(false)) {
            return Ok(Some(OtherProperties::Refused));
        }
        let checked = self.child(schema, keyword, at)?;
        Ok(checked.map(OtherProperties::Checked))
    }
}

fn fail(at: &str, reason: Reason) -> SchemaError {
    let at = if at.is_empty() { "/" } else { at }.to_string();
    SchemaError { at, reason }
}

fn below(at: &str, key: &str) -> String {
    format!("{at}/{}", escape_key(key))
}

fn refuse_unknown_keywords(schema: &Object, at: &str) -> Compiled<()> {
    let unknown = schema.keys().find(|keyword| !is_known(keyword));
    match unknown {
        Some(keyword) => Err(fail(at, Reason::UnknownKeyword(keyword.clone()))),
        None if !at.is_empty() && schema.contains_key("$id") => {
            Err(fail(at, Reason::UnknownKeyword("$id".to_string())))
        }
        None => Ok(()),
    }
}

fn is_known(keyword: &str) -> bool {
    let lists: [&[&str]; 6] = [
        &ANNOTATIONS,
        &GENERAL_KEYWORDS,
        &NUMBER_KEYWORDS,
        &STRING_KEYWORDS,
        &ARRAY_KEYWORDS,
        &OBJECT_KEYWORDS,
    ];
    keyword.starts_with(EXTENSION_PREFIX) || lists.iter().any(|list| list.contains(&keyword))
}

fn types(schema: &Object, at: &str) -> Compiled<Vec<JsonType>> {
    let Some(types) = schema.get("type") else {
        return Ok(Vec::new());
    };
    let at = below(at, "type");
    let names = match types {
        Value::String(name) => vec![name.clone()],
        several => texts(several, &at)?,
    };
    names
        .iter()
        .map(|name| {
            JsonType::ALL
                .into_iter()
                .find(|known| known.name() == name)
                .ok_or_else(|| fail(&at, Reason::WrongValue("a JSON type")))
        })
        .collect()
}

fn names(types: &[JsonType]) -> String {
    let names: Vec<_> = types.iter().map(|known| known.name()).collect();
    names.join(",")
}

fn checks_type_first(types: &[JsonType], schema: &Object) -> bool {
    let has_any = |keywords: &[&str]| keywords.iter().any(|keyword| schema.contains_key(*keyword));
    match types {
        [] => false,
        [JsonType::Number] => !has_any(&NUMBER_KEYWORDS),
        [JsonType::String] => !has_any(&STRING_KEYWORDS),
        [JsonType::Array] => !has_any(&ARRAY_KEYWORDS),
        [JsonType::Object] => !has_any(&OBJECT_KEYWORDS),
        _ => true,
    }
}

fn allowed(schema: &Object, at: &str) -> Compiled<Option<AllowedValues>> {
    let Some(values) = schema.get("enum") else {
        return Ok(None);
    };
    let values = list(values, &below(at, "enum"))?.to_vec();
    let listed: Vec<_> = values.iter().map(json::stringify).collect();
    Ok(Some(AllowedValues {
        values,
        listed: listed.join(", "),
    }))
}

fn number_rules(schema: &Object, at: &str) -> Compiled<NumberRules> {
    Ok(NumberRules {
        maximum: limit(schema, "maximum", at)?,
        minimum: limit(schema, "minimum", at)?,
        exclusive_maximum: limit(schema, "exclusiveMaximum", at)?,
        exclusive_minimum: limit(schema, "exclusiveMinimum", at)?,
    })
}

fn string_rules(schema: &Object, at: &str) -> Compiled<StringRules> {
    Ok(StringRules {
        max_length: limit(schema, "maxLength", at)?,
        min_length: limit(schema, "minLength", at)?,
        pattern: pattern_of(schema, at)?,
    })
}

fn pattern_of(schema: &Object, at: &str) -> Compiled<Option<Pattern>> {
    let Some(source) = schema.get("pattern") else {
        return Ok(None);
    };
    let at = below(at, "pattern");
    let source = text(source, &at)?.to_string();
    let regex = pattern::compile(&source).map_err(|error| fail(&at, error.into()))?;
    Ok(Some(Pattern { source, regex }))
}

fn unique_items(schema: &Object, at: &str) -> Compiled<Option<UniqueItems>> {
    match schema.get("uniqueItems") {
        None | Some(Value::Bool(false)) => return Ok(None),
        Some(Value::Bool(true)) => {}
        Some(_) => {
            let at = below(at, "uniqueItems");
            return Err(fail(&at, Reason::WrongValue("true or false")));
        }
    }
    let item_types = match schema.get("items") {
        Some(Value::Object(items)) => types(items, &below(at, "items"))?,
        _ => Vec::new(),
    };
    let is_simple = !item_types.is_empty()
        && !item_types.contains(&JsonType::Object)
        && !item_types.contains(&JsonType::Array);
    Ok(Some(if is_simple {
        UniqueItems::BySimpleTypes(item_types)
    } else {
        UniqueItems::ByPairs
    }))
}

fn dependent_required(schema: &Object, at: &str) -> Compiled<Vec<(String, Vec<String>)>> {
    let Some(dependencies) = schema.get("dependentRequired") else {
        return Ok(Vec::new());
    };
    let at = below(at, "dependentRequired");
    object(dependencies, &at)?
        .iter()
        .map(|(key, required)| Ok((key.clone(), texts(required, &below(&at, key))?)))
        .collect()
}

fn limit(schema: &Object, keyword: &str, at: &str) -> Compiled<Option<f64>> {
    let wrong = || fail(&below(at, keyword), Reason::WrongValue("a number"));
    schema
        .get(keyword)
        .map(|value| value.as_f64().ok_or_else(wrong))
        .transpose()
}

fn text<'a>(value: &'a Value, at: &str) -> Compiled<&'a str> {
    value
        .as_str()
        .ok_or_else(|| fail(at, Reason::WrongValue("a text")))
}

fn list<'a>(value: &'a Value, at: &str) -> Compiled<&'a [Value]> {
    match value.as_array() {
        Some(list) if !list.is_empty() => Ok(list),
        _ => Err(fail(at, Reason::WrongValue("a list with something in it"))),
    }
}

fn texts(value: &Value, at: &str) -> Compiled<Vec<String>> {
    let wrong = || fail(at, Reason::WrongValue("a list of texts"));
    value
        .as_array()
        .ok_or_else(wrong)?
        .iter()
        .map(|item| item.as_str().map(str::to_string).ok_or_else(wrong))
        .collect()
}

fn object<'a>(value: &'a Value, at: &str) -> Compiled<&'a Object> {
    value
        .as_object()
        .ok_or_else(|| fail(at, Reason::WrongValue("an object")))
}

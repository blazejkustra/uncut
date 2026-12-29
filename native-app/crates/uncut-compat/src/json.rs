use serde_json::{Map, Number, Value};

use crate::number;

pub type Object = Map<String, Value>;

const LAST_ARRAY_INDEX: u64 = u32::MAX as u64 - 1;

/// `JSON.parse`: every number is a double, and keys that are array indexes come first, in order.
///
/// Texts with half a surrogate pair and nesting deeper than 128 levels are errors.
pub fn parse(text: &str) -> serde_json::Result<Value> {
    serde_json::from_str(text).map(canonical)
}

/// The value as JavaScript would hold it (see `parse`).
pub fn canonical(value: Value) -> Value {
    match value {
        Value::Number(value) => value.as_f64().map_or(Value::Null, number),
        Value::Array(items) => items.into_iter().map(canonical).collect(),
        Value::Object(object) => Value::Object(canonical_object(object)),
        other => other,
    }
}

fn canonical_object(object: Object) -> Object {
    let object = object
        .into_iter()
        .map(|(key, value)| (key, canonical(value)))
        .collect();
    indexes_first(object)
}

/// A number as `parse` gives it: whole numbers without a fraction. NaN and infinities give null.
pub fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() <= number::MAX_SAFE_INTEGER {
        return Value::from(value as i64);
    }
    Number::from_f64(value).map_or(Value::Null, Value::Number)
}

/// `object[key] = value`: a key that is there keeps its place, a new one goes last, an array index
/// goes among the indexes at the front.
pub fn insert(object: &mut Object, key: &str, value: Value) {
    let is_new = object.insert(key.to_string(), value).is_none();
    if is_new && array_index(key).is_some() {
        *object = indexes_first(std::mem::take(object));
    }
}

fn indexes_first(object: Object) -> Object {
    if !object.keys().any(|key| array_index(key).is_some()) {
        return object;
    }
    let mut entries: Vec<_> = object.into_iter().collect();
    entries.sort_by_key(|(key, _)| array_index(key).unwrap_or(u64::MAX));
    entries.into_iter().collect()
}

fn array_index(key: &str) -> Option<u64> {
    let is_plain = key == "0" || !key.starts_with(['0', '+']);
    let index = key.parse().ok().filter(|_| is_plain)?;
    (index <= LAST_ARRAY_INDEX).then_some(index)
}

/// `JSON.stringify(value)`.
pub fn stringify(value: &Value) -> String {
    let mut text = String::new();
    Writer {
        text: &mut text,
        indent: None,
    }
    .value(value, 0);
    text
}

/// `JSON.stringify(value, null, indent)`.
pub fn stringify_pretty(value: &Value, indent: usize) -> String {
    let mut text = String::new();
    Writer::pretty(&mut text, indent).value(value, 0);
    text
}

/// Writes JSON into a text, piece by piece where some of it is written already.
pub struct Writer<'a> {
    text: &'a mut String,
    indent: Option<usize>,
}

impl<'a> Writer<'a> {
    pub fn pretty(text: &'a mut String, indent: usize) -> Self {
        Self {
            text,
            indent: Some(indent),
        }
    }

    /// Where the next piece begins.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// A piece that was written before, at the same depth.
    pub fn written(&mut self, piece: &str) {
        self.text.push_str(piece);
    }

    pub fn value(&mut self, value: &Value, depth: usize) {
        match value {
            Value::Null => self.text.push_str("null"),
            Value::Bool(value) => self.text.push_str(if *value { "true" } else { "false" }),
            Value::Number(value) => self.number(value),
            Value::String(value) => self.string(value),
            Value::Array(items) => self.list(items, depth),
            Value::Object(object) => self.object(object, depth),
        }
    }

    fn number(&mut self, value: &Number) {
        let value = value.as_f64().unwrap_or(f64::NAN);
        self.text.push_str(&number::to_text(value));
    }

    fn string(&mut self, value: &str) {
        if value.bytes().any(needs_escape) {
            self.text.push_str(&Value::from(value).to_string());
            return;
        }
        self.text.push('"');
        self.text.push_str(value);
        self.text.push('"');
    }

    fn list(&mut self, items: &[Value], depth: usize) {
        self.list_of(items, depth, |writer, item, depth| {
            writer.value(item, depth);
        });
    }

    /// `write` gets each item and the depth it is at.
    pub fn list_of<T>(
        &mut self,
        items: &[T],
        depth: usize,
        mut write: impl FnMut(&mut Self, &T, usize),
    ) {
        self.text.push('[');
        for (index, item) in items.iter().enumerate() {
            self.separate(index, depth + 1);
            write(self, item, depth + 1);
        }
        self.close(']', items.is_empty(), depth);
    }

    fn object(&mut self, object: &Object, depth: usize) {
        self.object_with(object, depth, |writer, _, value, depth| {
            writer.value(value, depth);
        });
    }

    /// `write` gets each key with its value, and the depth it is at.
    pub fn object_with(
        &mut self,
        object: &Object,
        depth: usize,
        mut write: impl FnMut(&mut Self, &str, &Value, usize),
    ) {
        self.text.push('{');
        for (index, (key, value)) in object.iter().enumerate() {
            self.separate(index, depth + 1);
            self.string(key);
            self.text
                .push_str(if self.indent.is_some() { ": " } else { ":" });
            write(self, key, value, depth + 1);
        }
        self.close('}', object.is_empty(), depth);
    }

    fn separate(&mut self, index: usize, depth: usize) {
        if index > 0 {
            self.text.push(',');
        }
        self.new_line(depth);
    }

    fn close(&mut self, bracket: char, is_empty: bool, depth: usize) {
        if !is_empty {
            self.new_line(depth);
        }
        self.text.push(bracket);
    }

    fn new_line(&mut self, depth: usize) {
        let Some(indent) = self.indent else { return };
        self.text.push('\n');
        self.text.extend(std::iter::repeat_n(' ', indent * depth));
    }
}

fn needs_escape(byte: u8) -> bool {
    byte < 0x20 || matches!(byte, b'"' | b'\\')
}

/// Whether two values are the same JSON, whatever the order of their keys.
pub fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equal(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| b.get(key).is_some_and(|other| equal(value, other)))
        }
        _ => a == b,
    }
}

/// `String(value)`: what a value looks like inside a text.
pub fn to_text(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => number::to_text(value.as_f64().unwrap_or(f64::NAN)),
        Value::String(value) => value.clone(),
        Value::Array(items) => join(items.iter(), ","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

/// `values.join(separator)`: null is an empty text.
pub fn join<'a>(values: impl Iterator<Item = &'a Value>, separator: &str) -> String {
    let texts: Vec<_> = values
        .map(|value| match value {
            Value::Null => String::new(),
            other => to_text(other),
        })
        .collect();
    texts.join(separator)
}

/// `Number(value)`, with the limits of `number::parse`.
pub fn to_number(value: &Value) -> f64 {
    match value {
        Value::Null => 0.0,
        Value::Bool(value) => f64::from(u8::from(*value)),
        Value::Number(value) => value.as_f64().unwrap_or(f64::NAN),
        other => number::parse(&to_text(other)),
    }
}

/// Whether `if (value)` runs its branch.
pub fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

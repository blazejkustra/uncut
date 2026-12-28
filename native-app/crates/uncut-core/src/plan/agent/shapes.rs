use std::sync::LazyLock;

use serde_json::{Map, Value};

const EDIT_OPS: &str = include_str!("../../../../../../spec/schema/edit-ops.schema.json");
const TOOLS: &str = include_str!("../../../../../../spec/agent/tools.json");

/// The ops that stand for others, and what their schemas are called.
const CONVENIENCE: [(&str, &str); 14] = [
    ("insert_text", "insertText"),
    ("insert_device_frame", "insertDeviceFrame"),
    ("place_item", "placeItem"),
    ("put_on_main", "putOnMain"),
    ("detach_audio", "detachAudio"),
    ("set_speed", "setSpeed"),
    ("replace_range", "replaceRange"),
    ("reframe", "reframe"),
    ("split_at_shots", "splitAtShots"),
    ("zoom_to", "zoomTo"),
    ("text_behind_subject", "textBehindSubject"),
    ("track", "track"),
    ("sync_by_sound", "syncBySound"),
    ("edit_captions", "editCaptions"),
];

static SHAPES: LazyLock<Vec<(String, String)>> = LazyLock::new(shapes);

/// An op's fields: `{"op":"trim_item", item, edge: "start"|"end", frames}`. None when there's no
/// such op.
pub fn op_shape(name: &str) -> Option<&'static str> {
    let shape = SHAPES.iter().find(|(op, _)| op == name);
    shape.map(|(_, shape)| shape.as_str())
}

/// The shape of each op that a refusal names. Empty when it names none.
pub fn shape_hint<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    let is_word = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
    let words = texts
        .into_iter()
        .flat_map(|text| text.split(|letter| !is_word(letter)));
    let mut hints = Vec::new();
    for word in words.filter(|word| word.contains('_')) {
        let hint = op_shape(word).map(|shape| format!("{word} takes {shape}"));
        hints.extend(hint.filter(|hint| !hints.contains(hint)));
    }
    if hints.is_empty() {
        return String::new();
    }
    let hints = hints.join("; ");
    format!("{hints}. docs_read edits has every field.")
}

/// Why the first op that isn't one is refused.
pub fn unknown_op(ops: &[Value]) -> Option<String> {
    let refusal = |(index, op): (usize, &Value)| {
        let Some(op) = op.as_object() else {
            return Some(format!(
                "ops[{index}] must be an object like {{\"op\":\"trim_item\", ...}}."
            ));
        };
        let name = op.get("op");
        if name.and_then(Value::as_str).and_then(op_shape).is_some() {
            return None;
        }
        let name = name.map_or_else(|| "undefined".to_owned(), Value::to_string);
        let known: Vec<_> = SHAPES.iter().map(|(name, _)| name.as_str()).collect();
        let known = known.join(", ");
        Some(format!(
            "ops[{index}]: unknown op {name}. The ops: {known}. docs_read edits gives each one's fields."
        ))
    };
    ops.iter().enumerate().find_map(refusal)
}

fn shapes() -> Vec<(String, String)> {
    let edits = schema(EDIT_OPS);
    let tools = schema(TOOLS);
    let plain = edits["$defs"]["op"]["oneOf"].as_array();
    let plain = plain.into_iter().flatten().map(|schema| {
        let name = schema["properties"]["op"]["const"].as_str();
        let name = name.unwrap_or_default().to_owned();
        let mut shape = fields_of(schema);
        if name == "set_transition" {
            shape.truncate(shape.len() - 1);
            shape.push_str(", allowTrim?: true}");
        }
        (name, shape)
    });
    let convenient = CONVENIENCE.iter();
    let convenient =
        convenient.map(|(name, schema)| ((*name).to_owned(), fields_of(&tools["$defs"][schema])));
    plain.chain(convenient).collect()
}

fn schema(json: &str) -> Value {
    serde_json::from_str(json).expect("the schemas are built in")
}

/// A value in a few letters: its choices written out, an object's fields, else nothing.
fn shape_of(schema: &Value) -> String {
    if let Some(choices) = schema["enum"].as_array() {
        let choices: Vec<_> = choices.iter().map(Value::to_string).collect();
        return choices.join("|");
    }
    let union = schema.get("oneOf").or_else(|| schema.get("anyOf"));
    if let Some(union) = union.and_then(Value::as_array) {
        let shapes = union.iter().map(|one| {
            let kind = || one["type"].as_str().unwrap_or_default().to_owned();
            let shape = shape_of(one);
            if shape.is_empty() { kind() } else { shape }
        });
        let shapes: Vec<_> = shapes.filter(|shape| !shape.is_empty()).collect();
        return shapes.join("|");
    }
    if schema.get("properties").is_some() {
        return fields_of(schema);
    }
    match schema["type"].as_str() {
        Some("null") => "null".to_owned(),
        Some("object") => "{…}".to_owned(),
        Some("array") => {
            let items = shape_of(&schema["items"]);
            let items = if items.is_empty() { "…" } else { &items };
            format!("[{items}]")
        }
        _ => String::new(),
    }
}

/// `solo` is left out: it's for the timeline's Option key.
fn fields_of(schema: &Value) -> String {
    let none = Map::new();
    let fields = schema["properties"].as_object().unwrap_or(&none);
    let required = schema["required"].as_array();
    let is_required = |name: &str| required.is_some_and(|all| all.iter().any(|one| one == name));
    let field = |(name, schema): (&String, &Value)| {
        if let Some(value) = schema.get("const") {
            return format!("\"{name}\":{value}");
        }
        let optional = if is_required(name) { "" } else { "?" };
        let shape = shape_of(schema);
        let colon = if shape.is_empty() { "" } else { ": " };
        format!("{name}{optional}{colon}{shape}")
    };
    let shown = fields.iter().filter(|(name, _)| *name != "solo");
    let fields: Vec<_> = shown.map(field).collect();
    format!("{{{}}}", fields.join(", "))
}

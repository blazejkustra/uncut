//! Shader effects: the definition a clip carries, and the rules that keep its WGSL bounded and away
//! from anything but its picture.

use std::collections::HashSet;
use std::sync::LazyLock;

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::pattern::{self, Regex};
use uncut_compat::{number, text};

/// The module of an effect that carries its own shader.
pub const SHADER_EFFECT: &str = "effect.shader";

const MAX_WGSL_LENGTH: usize = 16 * 1024;
const MAX_PARAMS: usize = 16;
const MAX_LABEL_LENGTH: usize = 40;
const MAX_LOOPS: usize = 4;
const MAX_LOOP_STEPS: f64 = 64.0;
const MAX_LOOP_DEPTH: usize = 2;
/// How far a `for` is read to find its bracket when loops are counted by depth.
const LOOP_HEAD_LENGTH: usize = 8;

static PARAM_KEY: LazyLock<Regex> = LazyLock::new(|| compiled("^[a-z][a-zA-Z0-9]{0,30}$"));
static HEX_COLOUR: LazyLock<Regex> = LazyLock::new(|| compiled("^#[0-9a-fA-F]{6}$"));
static EFFECT: LazyLock<Regex> = LazyLock::new(|| {
    compiled(
        r"\bfn\s+effect\s*\(\s*\w+\s*:\s*vec2<?f(?:32>)?\s*,\s*\w+\s*:\s*f32\s*,\s*\w+\s*:\s*vec2<?f(?:32>)?\s*,?\s*\)\s*->\s*vec4<?f(?:32>)?",
    )
});
static EFFECT_WITH_PARAMS: LazyLock<Regex> = LazyLock::new(|| {
    compiled(
        r"\bfn\s+effect\s*\(\s*\w+\s*:\s*vec2<?f(?:32>)?\s*,\s*\w+\s*:\s*f32\s*,\s*\w+\s*:\s*vec2<?f(?:32>)?\s*,\s*\w+\s*:\s*Params\s*,?\s*\)\s*->\s*vec4<?f(?:32>)?",
    )
});
static PARAMS_STRUCT: LazyLock<Regex> =
    LazyLock::new(|| compiled(r"\bstruct\s+Params\s*\{([^}]*)\}"));
static STRUCT_FIELD: LazyLock<Regex> = LazyLock::new(|| compiled(r"^(\w+)\s*:\s*(\w+(?:<\w+>)?)$"));
static LOOP: LazyLock<Regex> = LazyLock::new(|| compiled(r"\bfor\s*\("));
static LOOP_START: LazyLock<Regex> = LazyLock::new(|| compiled(r"^for\s*\("));
static COUNTED_LOOP: LazyLock<Regex> = LazyLock::new(|| {
    compiled(
        r"^for\s*\(\s*var\s+(\w+)\s*(?::\s*[iu]32\s*)?=\s*(-?\d+)[iu]?\s*;\s*(\w+)\s*(<=?)\s*(-?\d+)[iu]?\s*;\s*(\w+)\s*(\+\+|\+=\s*1[iu]?)\s*\)",
    )
});
static OWN_NAMES: LazyLock<Regex> = LazyLock::new(|| {
    pattern::compile_ignoring_case(r"\buncut\w*").expect("the pattern is a constant")
});

const BANNED: [(&str, &str); 8] = [
    (r"\bloop\b", "loop"),
    (r"\bwhile\b", "while"),
    ("@", "attributes (@...)"),
    (
        r"\benable\b|\brequires\b|\bdiagnostic\b",
        "enable, requires and diagnostic",
    ),
    (
        r"\bvar\s*<\s*(storage|uniform|workgroup|handle)\b",
        "bindings and storage",
    ),
    (
        r"\btexture_storage|\btextureStore\b|\batomic",
        "storage textures and atomics",
    ),
    (r"\bptr\s*<", "pointers"),
    (r"\boverride\b", "override"),
];
static BANNED_PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    BANNED
        .into_iter()
        .map(|(source, what)| (compiled(source), what))
        .collect()
});
static OWN_FRAME: LazyLock<Regex> =
    LazyLock::new(|| compiled(r"\b(fn|var|let|const|struct|alias)\s+frame\b"));

fn compiled(source: &str) -> Regex {
    pattern::compile(source).expect("the pattern is a constant or made of word characters")
}

/// Everything wrong with a shader's params and its WGSL (without comments), a sentence each.
pub fn shader_problems(params: &[Value], wgsl: &str) -> Vec<String> {
    let mut problems = param_problems(params);
    problems.extend(wgsl_problems(wgsl, params));
    problems
}

pub fn param_problems(params: &[Value]) -> Vec<String> {
    let mut problems = Vec::new();
    if params.len() > MAX_PARAMS {
        problems.push(format!("A shader takes at most {MAX_PARAMS} params."));
    }
    let mut seen = HashSet::new();
    for param in params {
        let key = param.get("key");
        let name = format!("The param \"{}\"", shown(key));
        match key.and_then(Value::as_str) {
            Some(key) if PARAM_KEY.is_match(key) => {
                if !seen.insert(key) {
                    problems.push(format!("{name} is there twice."));
                }
            }
            _ => problems.push(format!(
                "{name} needs a name of letters and digits that starts with a lower-case letter."
            )),
        }
        if !is_label(param.get("label")) {
            problems.push(format!(
                "{name} needs a label of 1–{MAX_LABEL_LENGTH} characters."
            ));
        }
        match param.get("type").and_then(Value::as_str) {
            Some("number") => problems.extend(number_param_problems(param, &name)),
            Some("color") if !is_colour(param.get("default")) => {
                problems.push(format!("{name}'s default must be a colour like #ff8800."));
            }
            Some("bool") if !param.get("default").is_some_and(Value::is_boolean) => {
                problems.push(format!("{name}'s default must be true or false."));
            }
            Some("color" | "bool") => {}
            _ => problems.push(format!(
                "{name} has a type Uncut doesn't know (number, color or bool)."
            )),
        }
    }
    problems
}

fn number_param_problems(param: &Value, name: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let finite = |key: &str| param.get(key).and_then(Value::as_f64);
    let range = finite("min").zip(finite("max"));
    match range.filter(|(min, max)| min < max) {
        None => problems.push(format!("{name} needs a min below its max.")),
        Some((min, max)) => {
            let is_inside = |default: f64| (min..=max).contains(&default);
            if !finite("default").is_some_and(is_inside) {
                problems.push(format!(
                    "{name}'s default must be a number from {} to {}.",
                    number::to_text(min),
                    number::to_text(max)
                ));
            }
        }
    }
    let fits = |step: f64| step > 0.0 && range.is_none_or(|(min, max)| step <= max - min);
    if param.get("step").is_some() && !finite("step").is_some_and(fits) {
        problems.push(format!("{name}'s step must be above 0 and fit its range."));
    }
    problems
}

fn is_label(label: Option<&Value>) -> bool {
    label.and_then(Value::as_str).is_some_and(|label| {
        !text::trim(label).is_empty() && text::utf16_len(label) <= MAX_LABEL_LENGTH
    })
}

pub fn is_colour(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_str)
        .is_some_and(|colour| HEX_COLOUR.is_match(colour))
}

/// A value inside a text, "undefined" when it is missing.
fn shown(value: Option<&Value>) -> String {
    value.map_or_else(|| "undefined".to_string(), json::to_text)
}

fn wgsl_type(param: &Value) -> &'static str {
    match param.get("type").and_then(Value::as_str) {
        Some("color") => "vec3f",
        _ => "f32",
    }
}

fn wgsl_problems(wgsl: &str, params: &[Value]) -> Vec<String> {
    let mut problems = Vec::new();
    let length = text::utf16_len(wgsl);
    if length > MAX_WGSL_LENGTH {
        let kilobytes = number::to_text(number::round(length as f64 / 1024.0));
        problems.push(format!(
            "The shader is {kilobytes} KB; at most {} KB.",
            MAX_WGSL_LENGTH / 1024
        ));
    }
    let (signature, sentence) = if params.is_empty() {
        (
            &EFFECT,
            "The shader needs fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f.",
        )
    } else {
        (
            &EFFECT_WITH_PARAMS,
            "The shader needs fn effect(uv: vec2f, t: f32, size: vec2f, p: Params) -> vec4f.",
        )
    };
    if !signature.is_match(wgsl) {
        problems.push(sentence.to_string());
    }
    if !params.is_empty() {
        problems.extend(params_struct_problem(wgsl, params));
    }
    problems.extend(banned_uses(wgsl));
    problems.extend(loop_problems(wgsl));
    problems
}

fn params_struct_problem(wgsl: &str, params: &[Value]) -> Option<String> {
    let Some(fields) = PARAMS_STRUCT.captures(wgsl) else {
        return Some("The shader needs struct Params with its params.".to_string());
    };
    let wanted: Vec<_> = params
        .iter()
        .map(|param| format!("{}: {}", shown(param.get("key")), wgsl_type(param)))
        .collect();
    let found: Vec<_> = fields[1]
        .split(',')
        .map(text::trim)
        .filter(|field| !field.is_empty())
        .map(struct_field)
        .collect();
    let (wanted, found) = (wanted.join(", "), found.join(", "));
    (found != wanted).then(|| {
        format!(
            "struct Params must be {{ {wanted} }} in that order (numbers and switches f32, colours vec3f); it is {{ {found} }}."
        )
    })
}

fn struct_field(field: &str) -> String {
    let Some(parts) = STRUCT_FIELD.captures(field) else {
        return "?".to_string();
    };
    let field_type = match &parts[2] {
        "vec3<f32>" => "vec3f",
        other => other,
    };
    format!("{}: {field_type}", &parts[1])
}

fn banned_uses(wgsl: &str) -> Vec<String> {
    let own = [
        (&*OWN_NAMES, "names starting with uncut (Uncut's own)"),
        (&*OWN_FRAME, "its own frame (Uncut's)"),
    ];
    BANNED_PATTERNS
        .iter()
        .map(|(pattern, what)| (pattern, *what))
        .chain(own)
        .filter(|(pattern, _)| pattern.is_match(wgsl))
        .map(|(_, what)| format!("Shaders can't use {what}."))
        .collect()
}

fn loop_problems(wgsl: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let loops: Vec<_> = LOOP.find_iter(wgsl).map(|found| found.start()).collect();
    if loops.len() > MAX_LOOPS {
        problems.push(format!("A shader has at most {MAX_LOOPS} for loops."));
    }
    for start in loops {
        problems.extend(counting_problems(&wgsl[start..]));
    }
    if loop_depth(wgsl) > MAX_LOOP_DEPTH {
        problems.push("Shaders nest for loops at most two deep.".to_string());
    }
    problems
}

/// What is wrong with the loop a text starts with.
fn counting_problems(wgsl: &str) -> Vec<String> {
    let head = COUNTED_LOOP
        .captures(wgsl)
        .filter(|head| head[1] == head[3] && head[1] == head[6]);
    let Some(head) = head else {
        return vec![
            "Each for loop must count a var up by one between two whole-number literals: for (var i = 0; i < 8; i++)."
                .to_string(),
        ];
    };
    let mut problems = Vec::new();
    let includes_last = &head[4] == "<=";
    let steps = number::parse(&head[5]) - number::parse(&head[2]) + f64::from(includes_last);
    if steps > MAX_LOOP_STEPS {
        problems.push(format!(
            "A for loop runs {} times; at most {}.",
            number::to_text(steps),
            number::to_text(MAX_LOOP_STEPS)
        ));
    }
    let counter = &head[1];
    let changed = compiled(&format!(
        r"\b{counter}\s*(?:[-+*/%&|^]?=(?:[^=]|$)|\+\+|--)"
    ));
    let body = &wgsl[head[0].len()..];
    if changed.is_match(&body[..block_end(body)]) {
        problems.push(format!(
            "The for loop's counter {counter} is changed inside the loop."
        ));
    }
    problems
}

/// Where the block that opens first ends, or the text when it never closes.
fn block_end(wgsl: &str) -> usize {
    let mut depth = 0;
    for (index, character) in wgsl.char_indices() {
        match character {
            '{' => depth += 1,
            '}' if depth == 1 => return index + 1,
            '}' if depth > 0 => depth -= 1,
            _ => {}
        }
    }
    wgsl.len()
}

fn loop_depth(wgsl: &str) -> usize {
    let mut deepest = 0;
    let mut blocks = Vec::new();
    let mut is_loop_next = false;
    let mut previous = ' ';
    for (index, character) in wgsl.char_indices() {
        match character {
            'f' if !is_word(previous) && starts_loop(&wgsl[index..]) => is_loop_next = true,
            '{' => {
                blocks.push(is_loop_next);
                is_loop_next = false;
                deepest = deepest.max(blocks.iter().filter(|is_loop| **is_loop).count());
            }
            '}' => {
                blocks.pop();
            }
            _ => {}
        }
        previous = character;
    }
    deepest
}

fn starts_loop(wgsl: &str) -> bool {
    let head: String = wgsl.chars().take(LOOP_HEAD_LENGTH).collect();
    LOOP_START.is_match(&head)
}

fn is_word(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

/// Values that aren't params, aren't of the param's type or are out of its range, a sentence each.
pub fn shader_value_problems(params: &[Value], values: &Value) -> Vec<String> {
    entries(values)
        .into_iter()
        .filter_map(|(key, value)| value_problem(params, &key, value))
        .collect()
}

/// `Object.entries(value)`: nothing for a value that isn't an object or a list.
fn entries(value: &Value) -> Vec<(String, &Value)> {
    match value {
        Value::Object(object) => object
            .iter()
            .map(|(key, value)| (key.clone(), value))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, value)| (index.to_string(), value))
            .collect(),
        _ => Vec::new(),
    }
}

fn value_problem(params: &[Value], key: &str, value: &Value) -> Option<String> {
    let key_of = |param: &Value| param.get("key").cloned().unwrap_or(Value::Null);
    let Some(param) = params.iter().find(|param| key_of(param) == *key) else {
        let keys: Vec<_> = params.iter().map(key_of).collect();
        let known = json::join(keys.iter(), ", ");
        let known = if known.is_empty() { "none" } else { &known };
        return Some(format!(
            "The shader has no param \"{key}\" (it has {known})."
        ));
    };
    match param.get("type").and_then(Value::as_str) {
        Some("number") if !is_in_range(param, value) => Some(format!(
            "\"{key}\" takes a number from {} to {}.",
            shown(param.get("min")),
            shown(param.get("max"))
        )),
        Some("color") if !is_colour(Some(value)) => {
            Some(format!("\"{key}\" takes a colour like #ff8800."))
        }
        Some("bool") if !value.is_boolean() => Some(format!("\"{key}\" takes true or false.")),
        _ => None,
    }
}

/// A missing limit limits nothing.
fn is_in_range(param: &Value, value: &Value) -> bool {
    let limit = |key: &str| param.get(key).map_or(f64::NAN, json::to_number);
    let (min, max) = (limit("min"), limit("max"));
    let is_outside = |value: f64| value < min || value > max;
    value.as_f64().is_some_and(|value| !is_outside(value))
}

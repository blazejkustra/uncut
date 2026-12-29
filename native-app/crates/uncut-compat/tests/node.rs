use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::{Value, json};
use uncut_compat::{collation, json as js, number, pattern, text};

const POW_TOLERANCE: f64 = 1e-15;

fn answers() -> Vec<Value> {
    let file = std::env::var_os("UNCUT_NODE_ANSWERS").map_or_else(
        || PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/node.jsonl")),
        PathBuf::from,
    );
    std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .map(|line| js::parse(line).unwrap())
        .collect()
}

fn f64_of(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn sign(ordering: Ordering) -> i32 {
    ordering as i32
}

fn ask(function: &str, input: &Value) -> Value {
    match function {
        "text" => json!(number::to_text(f64_of(input))),
        "round" => json!(number::to_text(number::round(f64_of(input)) + 0.0)),
        "fixed" => json!(number::to_fixed(
            f64_of(&input[0]),
            input[1].as_u64().unwrap() as u8
        )),
        "number" => json!(number::to_text(number::parse(str_of(input)))),
        "length" => json!(text::utf16_len(str_of(input))),
        "trim" => json!(text::trim(str_of(input))),
        "compare" => json!(sign(text::compare(str_of(&input[0]), str_of(&input[1])))),
        "names" => json!(sign(collation::compare(
            str_of(&input[0]),
            str_of(&input[1])
        ))),
        "plain" => {
            let text = str_of(input);
            json!([
                text::composed(text),
                text::decomposed(text),
                text::decomposed_to_plain(text)
            ])
        }
        "json" => {
            let value = js::parse(str_of(input)).unwrap();
            json!([js::stringify(&value), js::stringify_pretty(&value, 2)])
        }
        "valueText" => json!(js::to_text(input)),
        "valueNumber" => json!(number::to_text(js::to_number(input))),
        "truthy" => json!(js::is_truthy(input)),
        "pattern" => json!(
            pattern::compile(str_of(&input[0]))
                .unwrap()
                .is_match(str_of(&input[1]))
        ),
        other => panic!("no function {other}"),
    }
}

fn agrees(function: &str, input: &Value, expected: &Value) -> bool {
    if function == "pow" {
        let expected = f64_of(expected);
        let actual = number::pow(f64_of(&input[0]), f64_of(&input[1]));
        return (actual - expected).abs() <= POW_TOLERANCE * expected.abs();
    }
    js::equal(&ask(function, input), expected)
}

#[test]
fn answers_as_node_does() {
    let mut functions = BTreeSet::new();
    let mut differences = Vec::new();
    for answer in answers() {
        let function = str_of(&answer["fn"]);
        if !agrees(function, &answer["input"], &answer["expect"]) {
            differences.push(answer.to_string());
        }
        functions.insert(function.to_string());
    }
    assert!(
        differences.is_empty(),
        "{} differ:\n{}",
        differences.len(),
        differences[..differences.len().min(20)].join("\n")
    );
    assert_eq!(functions.len(), 15, "{functions:?}");
}

#[test]
fn a_new_array_index_goes_to_the_front() {
    let mut value = js::parse(r#"{"b":1,"7":2}"#).unwrap();
    let object = value.as_object_mut().unwrap();
    js::insert(object, "a", json!(3));
    js::insert(object, "3", json!(4));
    js::insert(object, "b", json!(5));
    assert_eq!(js::stringify(&value), r#"{"3":4,"7":2,"b":5,"a":3}"#);
}

#[test]
fn patterns_without_a_translation_are_refused() {
    for unknown in ["a(?=b)", "(?<!a)b", r"(a)\1", "[]", "[^]", "[+--]", "[a"] {
        assert!(pattern::compile(unknown).is_err(), "{unknown}");
    }
}

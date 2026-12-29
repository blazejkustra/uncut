//! What the evaluator does with schemas the project format doesn't have. ajv's own answers to the
//! format's schemas are in the judge's cases.

use serde_json::{Value, json};
use uncut_model::schema::Schema;

fn issues(schema: Value, value: Value) -> Vec<(String, String)> {
    let issues = Schema::compile(&schema).unwrap().issues(&value);
    issues
        .into_iter()
        .map(|issue| (issue.path, issue.message))
        .collect()
}

fn only_message(schema: Value, value: Value) -> String {
    let mut issues = issues(schema, value);
    assert_eq!(issues.len(), 1, "{issues:?}");
    issues.remove(0).1
}

#[test]
fn an_unknown_keyword_is_an_error() {
    for schema in [
        json!({"multipleOf": 2}),
        json!({"type": "string", "format": "date"}),
        json!({"properties": {"a": {"items": {"contains": {}}}}}),
        json!({"$ref": "#/$defs/none"}),
        json!({"type": "float"}),
    ] {
        assert!(Schema::compile(&schema).is_err(), "{schema}");
    }
}

#[test]
fn notes_and_own_keywords_are_allowed() {
    let schema = json!({"title": "A", "description": "b", "default": 1, "x-ui": {"any": 1}});
    assert!(Schema::compile(&schema).unwrap().is_valid(&json!(5)));
}

#[test]
fn one_of_stops_at_the_second_match() {
    let number = json!({"type": "number"});
    let text = json!({"type": "string"});
    let messages = |branches: Value| {
        let found = issues(json!({"oneOf": branches}), json!(1));
        found
            .into_iter()
            .map(|(_, message)| message)
            .collect::<Vec<_>>()
    };
    let not_one = "must match exactly one schema in oneOf";
    assert!(messages(json!([text, number])).is_empty());
    assert_eq!(messages(json!([number, number, number])), [not_one]);
    assert_eq!(messages(json!([number, number, text])), [not_one]);
    assert_eq!(
        messages(json!([text, number, number])),
        ["must be string", not_one]
    );
}

#[test]
fn equal_items_are_named_from_the_end() {
    let schema = json!({"type": "array", "uniqueItems": true});
    let message = only_message(schema, json!([{"a": 1}, 2, {"a": 1}, 2]));
    assert_eq!(
        message,
        "must NOT have duplicate items (items ## 1 and 3 are identical)"
    );
}

#[test]
fn a_missing_dependency_is_named_with_all_of_them() {
    let schema = json!({"type": "object", "dependentRequired": {"a": ["b", "c"]}});
    let messages = issues(schema, json!({"a": 1}));
    let message = "must have properties b, c when property a is present";
    assert_eq!(messages, vec![(String::new(), message.to_string()); 2]);
}

#[test]
fn keys_are_escaped_in_paths() {
    let schema = json!({"additionalProperties": {"type": "number"}});
    let found = issues(schema, json!({"a/b~c": "x"}));
    assert_eq!(found[0].0, "/a~1b~0c");
}

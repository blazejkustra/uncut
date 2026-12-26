//! Elements of a graphic: found, laid out in rows, and changed.

mod common;

use common::Desk;
use serde_json::Value;
use uncut_model::{GraphicElementEdit, Item, JsonField, Object};
use uncut_scene::{Fill, Node, NodeContent};
use uncut_script::{
    ElementChange, ElementKind, GraphicElement, Script, element_blocks, found_elements,
    plan_element_changes,
};

const FILM: &str = r##"
import { group, text, rect, progress } from "uncut";
export default function render(t, { width, height }) {
  return [
    group({ id: "scene" }, [
      t < 2 && text({ id: "hello", x: 100, y: 100, text: "Hello there", size: 60, opacity: progress(t, 0, 0.5) }),
      t >= 1 && t < 3 && group({ id: "card", x: 400 }, [
        rect({ id: "sheet", w: 300, h: 200, fill: "#223344" }),
        t >= 1.5 && text({ id: "late", text: "Late words", size: 40, x: 20 * t }),
      ]),
      rect({ id: "line", x: 0, y: 900, w: 100 * t, h: 4, fill: "#ffffff" }),
    ]),
  ];
}"##;

fn film() -> (Desk, Script) {
    let desk = Desk::new();
    let script = desk.load(FILM).expect("a script");
    (desk, script)
}

fn edit(json: &str) -> GraphicElementEdit {
    let value: Value = serde_json::from_str(json).expect("json");
    GraphicElementEdit::from_value(value).expect("an edit")
}

fn named<'a>(nodes: &'a [Node], key: &str) -> Option<&'a Node> {
    nodes.iter().find_map(|node| {
        if node.id.as_deref() == Some(key) {
            return Some(node);
        }
        match &node.content {
            NodeContent::Group { children, .. } => named(children, key),
            _ => None,
        }
    })
}

fn changed(script: &mut Script, edits: &[(&str, &str)], seconds: f64) -> Vec<Node> {
    let edits = edits
        .iter()
        .map(|(key, json)| ((*key).to_owned(), edit(json)));
    script.change_elements(edits.collect());
    script.nodes(seconds).expect("nodes")
}

#[test]
fn elements_are_found_with_their_times() {
    let (_desk, script) = film();
    let found = found_elements(&script).expect("elements");
    let elements: Vec<_> = found
        .elements
        .iter()
        .map(|one| (one.key.as_str(), one.from, one.parent.as_deref()))
        .collect();
    assert_eq!(
        elements,
        [
            ("line", [0.0, 120.0], None),
            ("hello", [0.0, 61.0], None),
            ("card", [28.0, 91.0], None),
            ("late", [44.0, 91.0], Some("card")),
        ]
    );
    let hello = &found.elements[1];
    assert_eq!(
        (hello.kind, hello.name.as_str()),
        (ElementKind::Text, "Hello there")
    );
    assert!(hello.is_plain && !hello.is_declared);
}

#[test]
fn a_graphic_without_parts_that_come_and_go_stays_one_block() {
    let desk = Desk::new();
    let script = desk.load(
        "import { rect } from 'uncut'; export default () => [rect({ id: 'a', w: 9, h: 9, fill: '#f00' })];",
    );
    let found = found_elements(&script.expect("a script")).expect("elements");
    assert!(found.elements.is_empty() && found.reason.is_some());
}

#[test]
fn a_change_of_looks_is_part_of_the_drawing() {
    let (_desk, mut script) = film();
    let before = script.nodes(1.0).expect("nodes");
    let looks = r##"{ "x": 10, "scale": 2, "opacity": 0.5, "color": "#ff0000", "text": "Bye" }"##;
    let nodes = changed(
        &mut script,
        &[("hello", looks), ("card", r#"{ "hidden": true }"#)],
        1.0,
    );
    let (own, was) = (named(&nodes, "hello"), named(&before, "hello"));
    let (own, was) = own.zip(was).expect("both");
    assert_eq!(
        (own.x, own.scale, own.opacity),
        (was.x + 10.0, [2.0; 2], 0.5 * was.opacity)
    );
    let NodeContent::Text(text) = &own.content else {
        panic!("a text");
    };
    assert_eq!(&*text.text, "Bye");
    assert!(matches!(&text.fill, Fill::Solid(color) if color.0 == [1.0, 0.0, 0.0, 1.0]));
    assert!(named(&nodes, "card").is_some_and(|card| card.is_hidden));
    script.change_elements(Vec::new());
    assert_eq!(script.nodes(1.0).expect("nodes"), before);
}

#[test]
fn an_element_plays_at_its_new_time() {
    let (_desk, mut script) = film();
    let later = r#"{ "from": [0, 60], "in": 75, "out": 135 }"#;
    let wanted = script.nodes(0.25).expect("nodes");
    let wanted = named(&wanted, "hello").expect("a text").clone();
    let nodes = changed(&mut script, &[("hello", later)], 2.75);
    assert_eq!(named(&nodes, "hello"), Some(&wanted));
    let NodeContent::Group { children, .. } = &nodes[0].content else {
        panic!("a group");
    };
    let order: Vec<_> = children
        .iter()
        .filter_map(|node| node.id.as_deref())
        .collect();
    assert_eq!(
        order,
        ["card", "hello", "line"],
        "before its next neighbour"
    );
    let gone = changed(&mut script, &[("hello", later)], 1.0);
    assert!(named(&gone, "hello").is_some_and(|text| text.is_hidden));
}

#[test]
fn one_inside_another_plays_at_its_own_time() {
    let (_desk, mut script) = film();
    let sooner = r#"{ "from": [45, 90], "in": 30, "out": 75 }"#;
    let nodes = changed(&mut script, &[("late", sooner)], 1.2);
    let card = named(&nodes, "card").expect("the card");
    let late = named(std::slice::from_ref(card), "late").expect("the words");
    assert!((late.x - 20.0 * 1.7).abs() < 1e-9, "{}", late.x);
}

fn elements_of(case: &Value) -> Vec<GraphicElement> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let elements = case["elements"].as_array().expect("elements").iter();
    elements
        .map(|one| GraphicElement {
            key: text(&one["key"]).expect("a key"),
            name: String::new(),
            kind: ElementKind::Text,
            parent: text(&one["parent"]),
            from: [0, 1].map(|end| one["from"][end].as_f64().expect("a frame")),
            text: text(&one["text"]),
            is_plain: false,
            is_declared: false,
        })
        .collect()
}

#[test]
fn rows_and_changes_are_those_of_the_typescript_app() {
    for line in include_str!("elements.json").lines() {
        let case: Value = serde_json::from_str(line).expect("json");
        let item = Item::from_value(case["item"].clone()).expect("an item");
        let elements = elements_of(&case);
        let blocks = element_blocks(&item, &elements);
        let blocks: Vec<Value> = blocks
            .iter()
            .map(|block| {
                let key = elements[block.element].key.as_str();
                serde_json::json!([key, block.from as i64, block.to as i64, block.row])
            })
            .collect();
        assert_eq!(Value::Array(blocks), case["blocks"], "{line}");
        let changes = case["changes"].as_array().expect("changes").iter();
        let changes: Vec<ElementChange> = changes
            .map(|change| ElementChange {
                element: elements
                    .iter()
                    .find(|element| change["element"] == element.key.as_str())
                    .expect("an element"),
                set: Object::from_value(change["set"].clone()).expect("fields"),
            })
            .collect();
        let op = plan_element_changes(&item, &elements, &changes, 30.0).to_value();
        assert_eq!(numbers(op), numbers(case["op"].clone()), "{line}");
    }
}

/// With every number as a fraction, so that 1 and 1.0 are the same.
fn numbers(value: Value) -> Value {
    match value {
        Value::Number(number) => serde_json::json!(number.as_f64()),
        Value::Array(list) => list.into_iter().map(numbers).collect(),
        Value::Object(entries) => {
            let entries = entries
                .into_iter()
                .map(|(key, value)| (key, numbers(value)));
            Value::Object(entries.collect())
        }
        other => other,
    }
}

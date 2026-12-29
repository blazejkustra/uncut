use std::collections::HashMap;
use std::ops::Range;

use uncut_model::GraphicElementEdit;
use uncut_scene::{Color, Fill, Node, NodeContent, TextNode, TextPart};
use unicode_segmentation::UnicodeSegmentation;

use super::{HANDLE, children, children_mut, file_moment, is_named};
use crate::color::parse_color;
use crate::error::ScriptError;

/// By the id of what they change, in the order of the ids.
pub type Edits = Vec<(String, GraphicElementEdit)>;

/// Two moments closer than this are one.
const SAME_MOMENT: f64 = 1e-6;

/// The drawing at a moment with the changes of the item. `draw` is the script.
pub fn edited(
    edits: &Edits,
    seconds: f64,
    fps: f64,
    draw: &dyn Fn(f64) -> Result<Vec<Node>, ScriptError>,
) -> Result<Vec<Node>, ScriptError> {
    let mut nodes = draw(seconds)?;
    let mut others: HashMap<u64, Vec<Node>> = HashMap::new();
    let mut taken = Vec::new();
    for (key, edit) in edits {
        let Some(moment) = own_moment(edit, seconds, fps) else {
            each_named(&mut nodes, key, &mut |node| node.is_hidden = true);
            continue;
        };
        if (moment - seconds).abs() < SAME_MOMENT {
            continue;
        }
        let other = match others.entry(moment.to_bits()) {
            std::collections::hash_map::Entry::Occupied(known) => known.into_mut(),
            std::collections::hash_map::Entry::Vacant(new) => new.insert(draw(moment)?),
        };
        match path_to(other, key) {
            Some(path) => taken.push((path, key)),
            None => each_named(&mut nodes, key, &mut |node| node.is_hidden = true),
        }
    }
    taken.sort_by_key(|(path, _)| path.len());
    for (path, key) in &taken {
        swap_in(&mut nodes, path, key);
    }
    for (key, edit) in edits {
        each_named(&mut nodes, key, &mut |node| dress(node, edit));
    }
    Ok(nodes)
}

/// The moment of the script that an element shows, `None` while it isn't there.
fn own_moment(edit: &GraphicElementEdit, seconds: f64, fps: f64) -> Option<f64> {
    let (Some(from), Some(start), Some(end)) = (&edit.from, edit.in_frame, edit.out_frame) else {
        return Some(seconds);
    };
    let [a, b] = from[..] else {
        return Some(seconds);
    };
    let now = [start / fps, end / fps];
    let is_there = seconds >= now[0] && seconds < now[1];
    is_there.then(|| file_moment([a / fps, b / fps], now, seconds, HANDLE))
}

/// A node with what lies around it, from the outermost to itself.
type Path = Vec<Step>;

struct Step {
    node: Node,
    /// The named nodes beside it, before and after.
    before: Vec<String>,
    after: Vec<String>,
}

fn path_to(nodes: &[Node], key: &str) -> Option<Path> {
    for (index, node) in nodes.iter().enumerate() {
        let deeper = if is_named(node, key) {
            Some(Vec::new())
        } else {
            path_to(children(node), key)
        };
        let Some(deeper) = deeper else { continue };
        let names = |nodes: &[Node]| {
            let names = nodes.iter().filter_map(|node| node.id.as_deref());
            names.map(str::to_owned).collect()
        };
        let step = Step {
            node: node.clone(),
            before: names(&nodes[..index]),
            after: names(&nodes[index + 1..]),
        };
        return Some(std::iter::once(step).chain(deeper).collect());
    }
    None
}

/// Puts the node of another moment in the place of today's. Where today has none, it comes with the
/// nameless nodes around it, next to the same neighbours.
fn swap_in(nodes: &mut Vec<Node>, path: &[Step], key: &str) {
    let Some(last) = path.last() else { return };
    let mut is_done = false;
    each_named(nodes, key, &mut |node| {
        *node = last.node.clone();
        is_done = true;
    });
    if is_done {
        return;
    }
    let around = path[..path.len() - 1].iter().rposition(|step| {
        let name = step.node.id.as_deref();
        name.is_some_and(|name| has_named(nodes, name))
    });
    let missing = &path[around.map_or(0, |index| index + 1)..];
    let Some(first) = missing.first() else { return };
    let alone = missing[..missing.len() - 1]
        .iter()
        .rev()
        .fold(last.node.clone(), |inner, step| {
            let mut outer = step.node.clone();
            if let Some(children) = children_mut(&mut outer) {
                *children = vec![inner];
            }
            outer
        });
    match around.and_then(|index| path[index].node.id.clone()) {
        None => insert(nodes, first, alone),
        Some(name) => each_named(nodes, &name, &mut |node| {
            if let Some(children) = children_mut(node) {
                insert(children, first, alone.clone());
            }
        }),
    }
}

fn insert(nodes: &mut Vec<Node>, step: &Step, node: Node) {
    let place_of = |name: &String| nodes.iter().position(|node| is_named(node, name));
    let after = step.before.iter().rev().find_map(place_of);
    let before = step.after.iter().find_map(place_of);
    let place = after.map(|index| index + 1).or(before);
    nodes.insert(place.unwrap_or(nodes.len()), node);
}

fn has_named(nodes: &[Node], key: &str) -> bool {
    let mut nodes = nodes.iter();
    nodes.any(|node| is_named(node, key) || has_named(children(node), key))
}

fn each_named(nodes: &mut [Node], key: &str, change: &mut dyn FnMut(&mut Node)) {
    for node in nodes {
        if is_named(node, key) {
            change(node);
        } else if let Some(children) = children_mut(node) {
            each_named(children, key, change);
        }
    }
}

/// The looks of an edit. It grows about the node's own anchor.
fn dress(node: &mut Node, edit: &GraphicElementEdit) {
    if edit.hidden == Some(true) {
        node.is_hidden = true;
        return;
    }
    node.x += edit.x.unwrap_or(0.0);
    node.y += edit.y.unwrap_or(0.0);
    let scale = edit.scale.unwrap_or(1.0);
    node.scale = node.scale.map(|own| own * scale);
    node.opacity *= edit.opacity.unwrap_or(1.0);
    if let Some(color) = edit
        .color
        .as_deref()
        .and_then(|color| parse_color(color).ok())
    {
        paint(node, color);
    }
    if let (Some(text), NodeContent::Text(node)) = (&edit.text, &mut node.content) {
        reword(node, text, edit.source_length);
    }
}

/// A text or a shape in another colour, or the texts inside.
fn paint(node: &mut Node, color: Color) {
    match &mut node.content {
        NodeContent::Text(text) => text.fill = Fill::Solid(color),
        NodeContent::Shape(shape) => shape.fill = Some(Fill::Solid(color)),
        _ => {
            for child in children_mut(node).into_iter().flatten() {
                if !matches!(child.content, NodeContent::Shape(_)) {
                    paint(child, color);
                }
            }
        }
    }
}

/// Other words. One that is being typed shows the same share of them as it did of the old ones.
fn reword(node: &mut TextNode, text: &str, source_length: Option<f64>) {
    let shown = ink_length(&node.text);
    let share = source_length.map_or(1.0, |whole| shown / whole.max(1.0));
    let letters: Vec<&str> = text.graphemes(true).collect();
    let count = if share < 1.0 {
        (share * letters.len() as f64).round() as usize
    } else {
        letters.len()
    };
    let text: String = letters[..count.min(letters.len())].concat();
    node.parts = parts_for(&node.parts, &node.text, &text);
    node.spans = Default::default();
    node.text = text.into();
}

pub(super) fn ink_length(text: &str) -> f64 {
    text.chars()
        .filter(|letter| !letter.is_whitespace())
        .count() as f64
}

/// How the parts of the old text come and go, spread over those of the new one.
fn parts_for(old: &[TextPart], before: &str, text: &str) -> Vec<TextPart> {
    let Some(last) = old.len().checked_sub(1) else {
        return Vec::new();
    };
    let is_words = old.iter().any(|part| {
        let own = before.get(part.range.clone()).unwrap_or_default();
        own.graphemes(true).nth(1).is_some()
    });
    let ranges: Vec<Range<usize>> = if is_words {
        let words = text.split_word_bound_indices();
        let words = words.filter(|(_, word)| !word.trim().is_empty());
        words.map(|(at, word)| at..at + word.len()).collect()
    } else {
        let letters = text.grapheme_indices(true);
        letters.map(|(at, own)| at..at + own.len()).collect()
    };
    let steps = ranges.len().saturating_sub(1).max(1);
    let spread = ranges.into_iter().enumerate();
    spread
        .map(|(index, range)| TextPart {
            range,
            ..old[index * last / steps].clone()
        })
        .collect()
}

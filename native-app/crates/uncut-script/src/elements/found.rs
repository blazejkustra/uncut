use std::collections::HashMap;

use uncut_scene::{Node, NodeContent};

use super::{Span, children};
use crate::error::ScriptError;
use crate::script::Script;

/// Moments looked at in a second, and in all.
const RATE: f64 = 15.0;
const MOST_MOMENTS: f64 = 240.0;
/// Fainter parts aren't on screen.
const SEEN: f64 = 0.02;
/// What is there for at least this share of the graphic and holds others isn't an element itself.
const WRAPPER_SHARE: f64 = 0.9;
/// One that comes and goes with what holds it, give or take this many frames, isn't listed.
const SAME_SPAN: f64 = 3.0;
const LONGEST_NAME: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementKind {
    Text,
    Image,
    Drawing,
    Box,
}

/// One element, in frames from the graphic's start.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphicElement {
    pub key: String,
    pub name: String,
    pub kind: ElementKind,
    pub parent: Option<String>,
    /// When the script shows it.
    pub from: Span,
    pub text: Option<String>,
    /// It is one text, whose words can be replaced.
    pub is_plain: bool,
    /// The script says when it comes and goes.
    pub is_declared: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoundElements {
    pub elements: Vec<GraphicElement>,
    /// Why the graphic stays one block, in words for the UI.
    pub reason: Option<&'static str>,
    /// What the graphic is drawn with, its script's own values included.
    pub props: serde_json::Map<String, serde_json::Value>,
}

const ONE_BLOCK: &str = "This graphic has no elements with an id that come and go, so it stays one block. Edit it as a whole, or ask the agent to rebuild it with separate elements.";

struct Seen {
    key: String,
    parent: Option<String>,
    name: Option<String>,
    kind: ElementKind,
    text: String,
    is_plain: bool,
    declared: Option<(f64, Option<f64>)>,
    /// The first and the last moment it is on screen.
    moments: Option<(usize, usize)>,
}

/// The elements in the order they appear.
pub fn found_elements(script: &Script) -> Result<FoundElements, ScriptError> {
    let graphic = script.graphic();
    let count = (graphic.duration * RATE).ceil().clamp(1.0, MOST_MOMENTS);
    let step = graphic.duration / count;
    let mut list = Scan::default();
    for moment in 0..count as usize {
        let drawn = script.evaluate(moment as f64 * step)?;
        for element in &drawn.elements {
            list.name(element);
        }
        list.look(&drawn.nodes, None, 1.0, moment);
    }
    let frames = (graphic.duration * graphic.fps).round();
    let span = |seen: &Seen| -> Option<Span> {
        if let Some((at, out)) = seen.declared {
            let out = out.map_or(frames, |out| (out * graphic.fps).round());
            return Some([(at * graphic.fps).round(), out]);
        }
        let (first, last) = seen.moments?;
        let start = if first == 0 {
            0.0
        } else {
            ((first - 1) as f64 * step * graphic.fps).floor()
        };
        let end = if last + 1 >= count as usize {
            frames
        } else {
            (((last + 1) as f64 * step * graphic.fps).ceil() + 1.0).min(frames)
        };
        Some([start, end])
    };
    Ok(FoundElements {
        props: script.props(),
        ..listed(&list.seen, span, frames)
    })
}

#[derive(Default)]
struct Scan {
    seen: Vec<Seen>,
    places: HashMap<String, usize>,
}

impl Scan {
    fn entry(&mut self, key: &str) -> &mut Seen {
        let place = *self.places.entry(key.to_owned()).or_insert_with(|| {
            self.seen.push(Seen {
                key: key.to_owned(),
                parent: None,
                name: None,
                kind: ElementKind::Box,
                text: String::new(),
                is_plain: false,
                declared: None,
                moments: None,
            });
            self.seen.len() - 1
        });
        &mut self.seen[place]
    }

    fn name(&mut self, element: &crate::Element) {
        let seen = self.entry(&element.id);
        seen.name = element.name.as_deref().map(str::to_owned);
        seen.kind = match element.kind {
            "text" => ElementKind::Text,
            "image" | "footage" => ElementKind::Image,
            "group" | "row" | "column" | "component" => ElementKind::Box,
            _ => ElementKind::Drawing,
        };
        if element.at.is_some() || element.out.is_some() {
            seen.declared = Some((element.at.unwrap_or(0.0), element.out));
        }
    }

    fn look(&mut self, nodes: &[Node], parent: Option<&str>, opacity: f64, moment: usize) {
        for node in nodes.iter().filter(|node| !node.is_hidden) {
            let opacity = opacity * node.opacity;
            if opacity < SEEN || node.scale.contains(&0.0) {
                continue;
            }
            let key = node.id.as_deref();
            if let Some(key) = key {
                let text = text_of(node);
                let seen = self.entry(key);
                seen.parent = parent.map(str::to_owned);
                seen.is_plain = matches!(node.content, NodeContent::Text(_));
                if text.len() > seen.text.len() {
                    seen.text = text;
                }
                let first = seen.moments.map_or(moment, |(first, _)| first);
                seen.moments = Some((first, moment));
            }
            self.look(children(node), key.or(parent), opacity, moment);
        }
    }
}

fn text_of(node: &Node) -> String {
    let NodeContent::Text(text) = &node.content else {
        let inside = children(node).iter().map(text_of);
        let inside: Vec<String> = inside.filter(|text| !text.is_empty()).collect();
        return inside.join(" ");
    };
    text.text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn listed(all: &[Seen], span: impl Fn(&Seen) -> Option<Span>, duration: f64) -> FoundElements {
    let spans: HashMap<&str, Span> = all
        .iter()
        .filter_map(|seen| Some((seen.key.as_str(), span(seen)?)))
        .collect();
    let by_key: HashMap<&str, &Seen> = all.iter().map(|seen| (seen.key.as_str(), seen)).collect();
    let above = |seen: &Seen| by_key.get(seen.parent.as_deref()?).copied();
    let is_wrapper = |seen: &Seen| {
        let holds_some = all
            .iter()
            .any(|other| other.parent.as_ref() == Some(&seen.key));
        let own = spans.get(seen.key.as_str());
        holds_some && own.is_some_and(|[from, to]| to - from >= duration * WRAPPER_SHARE)
    };
    let holder = |seen: &Seen| {
        let mut holder = above(seen);
        while let Some(wrapper) = holder.filter(|holder| is_wrapper(holder)) {
            holder = above(wrapper);
        }
        holder
    };
    let is_as_its_holder = |seen: &Seen| {
        let other = holder(seen).and_then(|holder| spans.get(holder.key.as_str()));
        let own = spans.get(seen.key.as_str());
        own.zip(other).is_some_and(|(own, other)| {
            (own[0] - other[0]).abs() <= SAME_SPAN && (own[1] - other[1]).abs() <= SAME_SPAN
        })
    };
    let has_declared = all.iter().any(|seen| seen.declared.is_some());
    let is_listed = |seen: &Seen| {
        let is_wanted = if has_declared {
            seen.declared.is_some()
        } else {
            !is_wrapper(seen) && !is_as_its_holder(seen)
        };
        is_wanted && spans.contains_key(seen.key.as_str())
    };
    let parent_of = |seen: &Seen| {
        let mut parent = above(seen);
        while let Some(other) = parent.filter(|parent| !is_listed(parent)) {
            parent = above(other);
        }
        parent.map(|parent| parent.key.clone())
    };
    let wanted = all.iter().filter(|seen| is_listed(seen));
    let mut elements: Vec<GraphicElement> = wanted
        .map(|seen| GraphicElement {
            key: seen.key.clone(),
            name: name_of(seen),
            kind: seen.kind,
            parent: parent_of(seen),
            from: spans[seen.key.as_str()],
            text: (!seen.text.is_empty()).then(|| seen.text.clone()),
            is_plain: seen.is_plain,
            is_declared: seen.declared.is_some(),
        })
        .collect();
    elements.sort_by(|a, b| {
        let start = a.from[0].total_cmp(&b.from[0]);
        start.then(b.from[1].total_cmp(&a.from[1]))
    });
    let timed = elements
        .iter()
        .filter(|element| element.from[1] - element.from[0] < duration * WRAPPER_SHARE);
    if timed.count() >= 2 {
        return FoundElements {
            elements,
            ..FoundElements::default()
        };
    }
    FoundElements {
        reason: Some(ONE_BLOCK),
        ..FoundElements::default()
    }
}

fn name_of(seen: &Seen) -> String {
    if let Some(name) = &seen.name {
        return name.clone();
    }
    if seen.text.is_empty() {
        return seen.key.clone();
    }
    if seen.text.chars().count() <= LONGEST_NAME {
        return seen.text.clone();
    }
    let start = seen.text.chars().take(LONGEST_NAME - 1);
    start.chain(['…']).collect()
}

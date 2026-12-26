//! Finds scripts whose picture depends on what was drawn before.

use uncut_scene::{Flex, Node, NodeContent};

use crate::error::ScriptError;
use crate::script::{Drawn, Graphic, Patience, Script, SharedResolver, Surroundings};

const SAMPLES: u32 = 12;

/// Draws a few moments forwards and backwards, each in a sandbox of its own, and refuses the script
/// when one of them differs. Gives the drawings in the order of their moments.
pub fn check(
    graphic: &Graphic,
    around: &Surroundings,
    resolver: &SharedResolver,
) -> Result<Vec<(f64, Drawn)>, ScriptError> {
    let load = || {
        let (graphic, around) = (graphic.clone(), around.clone());
        Script::load(graphic, around, resolver.clone(), Patience::Preview)
    };
    let moments = moments(graphic);
    let (forwards, backwards) = (load()?, load()?);
    let mut there = Vec::new();
    for seconds in &moments {
        there.push((*seconds, forwards.evaluate(*seconds)?));
    }
    for (seconds, drawn) in there.iter().rev() {
        let again = backwards.evaluate(*seconds)?;
        if let Some(place) = difference(&drawn.nodes, &again.nodes) {
            let message = format!(
                "{place} depends on what was drawn before. Work everything out from t: no \
                 variables that change between calls"
            );
            return Err(forwards.refusal(*seconds, message));
        }
    }
    Ok(there)
}

/// Whole frames, spread over the graphic, the first and the last one among them.
fn moments(graphic: &Graphic) -> Vec<f64> {
    let last = (graphic.duration * graphic.fps - 1.0).max(0.0);
    let frame = |sample: u32| (last * f64::from(sample) / f64::from(SAMPLES - 1)).round();
    let mut frames: Vec<f64> = (0..SAMPLES).map(frame).collect();
    frames.dedup();
    frames
        .into_iter()
        .map(|frame| frame / graphic.fps)
        .collect()
}

/// Where two drawings differ.
fn difference(one: &[Node], other: &[Node]) -> Option<String> {
    if one.len() != other.len() {
        return Some("the number of nodes".to_owned());
    }
    let pairs = one.iter().zip(other).enumerate();
    pairs
        .filter(|(_, (one, other))| one != other)
        .map(|(index, (one, other))| {
            let own = one
                .id
                .as_deref()
                .map_or_else(|| format!("node {index}"), |id| format!("{id:?}"));
            let deeper = children(one)
                .zip(children(other))
                .and_then(|(one, other)| difference(one, other));
            match deeper {
                Some(deeper) => format!("{own} > {deeper}"),
                None => own,
            }
        })
        .next()
}

fn children(node: &Node) -> Option<&[Node]> {
    match &node.content {
        NodeContent::Group { children, .. } => Some(children),
        NodeContent::Flex(flex) => {
            let Flex { children, .. } = &**flex;
            Some(children)
        }
        _ => None,
    }
}

//! Texts, components and backgrounds that the library puts on the timeline.

use serde_json::json;
use uncut_core::plan::{
    Added, DefaultLengths, NewComponent, NewGraphic, PluginLooks, Snap, TextPreset,
};
use uncut_core::text::name_shipped_fonts;
use uncut_model::{Id, Object};

use super::super::board::Board;
use super::style::with_whole_words;
use super::{Plan, Planned};

/// What a tile of the Titles section adds.
#[derive(Clone, Debug, PartialEq)]
pub enum New {
    Text(TextPreset),
    Component(NewComponent),
    Graphic(NewGraphic),
    Background,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Spot {
    Usual,
    /// With its middle there, in pixels of the canvas.
    Canvas(f64, f64),
    /// Under this item, for as long as it lasts.
    Behind(Id),
}

/// With where the playhead goes to show what has moved in.
type Shown = Result<(Plan, Option<f64>), String>;

/// Every component that moves in is there after a second.
fn moved_in(board: &Board, new: &NewComponent, start: f64) -> Option<f64> {
    let is_still = new.component == "component.device-frame";
    (!is_still).then(|| start + board.fps.round())
}

fn background() -> Object {
    let props = json!({ "color": "#0B1D3A" });
    props.as_object().cloned().unwrap_or_default()
}

fn planned(
    board: &Board,
    new: &New,
    looks: &PluginLooks,
    frame: f64,
    spot: &Spot,
    lengths: DefaultLengths,
) -> Result<(Added, Option<f64>), String> {
    let desk = board.desk();
    let at = match spot {
        Spot::Canvas(x, y) => Some((*x, *y)),
        _ => None,
    };
    let behind = match spot {
        Spot::Behind(item) => Some(item.as_str()),
        _ => None,
    };
    match new {
        New::Text(preset) => {
            let mut text = desk.add_text(preset, frame, at, looks, lengths)?;
            name_shipped_fonts(desk.project(), &mut text.added.plan.ops);
            Ok((text.added, text.show))
        }
        New::Component(new) => {
            let added = desk.add_component(new, frame, at)?;
            let show = moved_in(board, new, added.start);
            Ok((added, show))
        }
        New::Graphic(new) => Ok((desk.add_graphic(new, frame)?, None)),
        New::Background => {
            let added = desk.add_background(&background(), frame, behind, lengths)?;
            Ok((added, None))
        }
    }
}

pub fn add_new(
    board: &Board,
    new: &New,
    looks: &PluginLooks,
    frame: f64,
    spot: &Spot,
    lengths: DefaultLengths,
) -> Shown {
    let (added, show) = planned(board, new, looks, frame, spot, lengths)?;
    let plan = Plan::from(added.plan).selecting(vec![added.item]);
    Ok((with_whole_words(board, plan), show))
}

/// Where a dragged one lands. The planner chooses the lane, since some draw over others.
pub fn drop_new(
    board: &Board,
    new: &New,
    looks: &PluginLooks,
    start: f64,
    snap: Option<&Snap>,
    lengths: DefaultLengths,
) -> Planned {
    let start = start.round().max(0.0);
    let hit = snap.and_then(|snap| snap.nearest([start]));
    let frame = hit.map_or(start, |hit| hit.at);
    let (added, _) = planned(board, new, looks, frame, &Spot::Usual, lengths)?;
    let snapped = hit.filter(|_| added.start == frame).map(|hit| hit.at);
    let landing = with_whole_words(board, Plan::landing(board, added.plan)?);
    Ok(landing.stuck_to(snapped).selecting(vec![added.item]))
}

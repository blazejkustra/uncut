//! What a crop keeps of a picture, set where it is seen.

use std::sync::Arc;

use serde_json::Value as Json;
use uncut_core::Timeline;
use uncut_core::clip_box::Rect;
use uncut_model::Item;

use super::super::board::{Board, Clip};
use super::{Placement, Plan, Planned, add_effect, placed, put, remove_effect, set_effect_number};
use crate::values::effects::CROP;
use crate::values::{Value, picture_box, read};

fn numbers(area: &Rect) -> [(&'static str, f64); 4] {
    [("x", area.x), ("y", area.y), ("w", area.w), ("h", area.h)]
}

fn overlap(one: &Rect, other: &Rect) -> Rect {
    let (x, y) = (one.x.max(other.x), one.y.max(other.y));
    Rect {
        x,
        y,
        w: (one.x + one.w).min(other.x + other.w) - x,
        h: (one.y + one.h).min(other.y + other.h) - y,
    }
}

/// The part of the box that a crop can keep, and the one it keeps, from the corner of the box.
pub fn crop_now(board: &Board, clip: &Clip, frame: f64) -> (Rect, Rect) {
    let room = picture_box(board, clip, frame).visible_part();
    let of = |key: &str| {
        let param = CROP.params.iter().find(|param| param.key == key);
        param.map_or(0.0, |param| read(board, clip, Value::Effect(param), frame))
    };
    let kept = Rect {
        x: of("x"),
        y: of("y"),
        w: of("w"),
        h: of("h"),
    };
    let kept = overlap(&kept, &room);
    let is_seen = kept.w >= 1.0 && kept.h >= 1.0;
    (room, if is_seen { kept } else { room })
}

/// Whether the crop hides what is inside of it.
pub fn crops_the_inside(item: &Item) -> bool {
    let effects = item.effects.as_deref().unwrap_or_default();
    let crop = super::used(effects, CROP.module).and_then(|it| it.params.as_ref());
    crop.is_some_and(|params| params.get("invert") == Some(&Json::Bool(true)))
}

/// Keeps this part of the box, and moves the box when the picture slides under the crop.
pub fn set_crop(board: &Board, id: &str, kept: &Rect, to: &Placement, frame: f64) -> Planned {
    let name = board.at(placed(board, id)?).name.clone();
    let mut plan = Plan::default();
    let mut now = None;
    let mut add = |one: &dyn Fn(&Board) -> Planned| -> Result<(), String> {
        let one = one(now.as_ref().unwrap_or(board))?;
        if !one.ops.is_empty() {
            plan.ops.extend(one.ops);
            now = plan.made(board).map(|timeline| Board::new(&timeline));
        }
        Ok(())
    };
    add(&|board| add_effect(board, id, &CROP))?;
    for (key, value) in numbers(kept) {
        let param = CROP.params.iter().find(|param| param.key == key);
        let param = param.ok_or("A crop has no such side.")?;
        add(&|board| set_effect_number(board, id, param, value.round(), frame))?;
    }
    if *to != Placement::default() {
        add(&|board| put(board, id, to, frame, "Crop"))?;
    }
    plan.summary = format!("Crop {name}");
    Ok(plan)
}

/// The project with the whole picture of an item, for whoever changes its crop.
pub fn uncropped(timeline: Arc<Timeline>, id: &str) -> Arc<Timeline> {
    let board = Board::new(&timeline);
    let plan = remove_effect(&board, id, CROP.module).ok();
    let whole = plan.and_then(|plan| plan.made(&board));
    whole.map_or(timeline, Arc::new)
}

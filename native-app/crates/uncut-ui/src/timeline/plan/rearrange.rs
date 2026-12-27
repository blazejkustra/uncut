//! What the menus change about items, tracks and marked stretches.

use serde_json::Value;
use uncut_core::edit::{SectionPlan, lock_around, lock_rest, mark_section, remove_section};
use uncut_core::plan::{ItemSwitch, LayerStep};
use uncut_model::{Id, ItemType, JsonField, Object, ResolveReviewNotes, SectionState, TrackKind};

use super::super::board::Board;
use super::item::{set_item, single};
use super::{Plan, Planned, placed, reset_box};

pub fn put_on_main(board: &Board, id: &str) -> Planned {
    let put = board.desk().put_on_main(id, None)?;
    Ok(Plan::from(put.plan).selecting(vec![put.item]))
}

pub fn fit_to_video(board: &Board, id: &str) -> Planned {
    Ok(board.desk().fit_to_video(id)?.plan.into())
}

pub fn nest(board: &Board, ids: &[Id]) -> Planned {
    Ok(board.desk().nest(ids)?.into())
}

pub fn unnest(board: &Board, id: &str) -> Planned {
    Ok(board.desk().unnest(id)?.into())
}

pub fn group(board: &Board, ids: &[Id]) -> Planned {
    Ok(board.desk().group(ids)?.into())
}

pub fn ungroup(board: &Board, ids: &[Id]) -> Planned {
    Ok(board.desk().ungroup(ids)?.into())
}

pub fn switch_item(board: &Board, id: &str, switch: ItemSwitch) -> Planned {
    Ok(board.desk().switch_item(id, switch)?.into())
}

pub fn replace_media(board: &Board, id: &str, media: &str) -> Planned {
    placed(board, id)?;
    Ok(board.desk().replace_media(id, media)?.into())
}

pub fn rename_item(board: &Board, id: &str, name: &str) -> Planned {
    placed(board, id)?;
    Ok(board.desk().rename_item(id, name).into())
}

/// Without letters the name stays.
pub fn rename_media(board: &Board, media: &str, name: &str) -> Plan {
    let plan = board.desk().rename_media(media, name);
    plan.map(Plan::from).unwrap_or_default()
}

pub fn remove_media(board: &Board, media: &str) -> Planned {
    Ok(board.desk().remove_media(media)?.plan.into())
}

/// Plays a media from its start between In and Out.
pub fn replace_marked(
    board: &Board,
    media: &str,
    marks: (Option<f64>, Option<f64>),
    selected: Option<&str>,
) -> Planned {
    let replaced = board.desk().replace_marks(media, marks, selected, 0.0)?;
    Ok(Plan::from(replaced.plan).selecting(vec![replaced.piece]))
}

pub fn add_track_beside(board: &Board, kind: TrackKind, near: Option<&str>) -> Plan {
    board.desk().add_track(kind, near).into()
}

pub fn move_layer(board: &Board, id: &str, step: LayerStep) -> Planned {
    Ok(board.desk().move_layer(id, step)?.plan.into())
}

/// Pictures fill the canvas again, texts and graphics go back to where their style puts them.
pub fn reset_position(board: &Board, id: &str) -> Planned {
    let clip = board.at(placed(board, id)?);
    let plan = match clip.item.item_type {
        ItemType::Text | ItemType::Graphic | ItemType::Captions => {
            let transform = clip.item.transform.as_ref();
            let mut transform = transform.map_or(Value::Null, JsonField::to_value);
            if let Some(fields) = transform.as_object_mut() {
                fields.retain(|key, _| !matches!(key.as_str(), "x" | "y" | "w"));
            }
            let is_empty = transform.as_object().is_none_or(Object::is_empty);
            let transform = if is_empty { Value::Null } else { transform };
            let set = [("transform", transform), ("keys", Value::Null)];
            let set = set.map(|(key, value)| (key.to_string(), value));
            let summary = format!("Reset the position of {}", clip.name);
            set_item(board, id, Object::from_iter(set), summary)?
        }
        _ => reset_box(board, id)?,
    };
    match plan.ops.is_empty() {
        true => Err("It's already where it starts.".to_string()),
        false => Ok(plan),
    }
}

impl From<SectionPlan> for Plan {
    fn from(plan: SectionPlan) -> Self {
        Self {
            ops: plan.ops,
            summary: plan.summary.to_string(),
            ..Self::default()
        }
    }
}

pub fn mark_stretch(board: &Board, span: (f64, f64), state: SectionState) -> Planned {
    let (_, plan) = mark_section(&board.project, span, state, "")?;
    Ok(plan.into())
}

pub fn unmark_stretch(board: &Board, id: &str) -> Planned {
    Ok(remove_section(&board.project, id)?.into())
}

/// Locks everything that isn't marked to be made again.
pub fn lock_the_rest(board: &Board) -> Planned {
    Ok(lock_rest(&board.project)?.into())
}

pub fn lock_around_stretch(board: &Board, span: (f64, f64)) -> Planned {
    Ok(lock_around(&board.project, span)?.into())
}

pub fn resolve_note(id: &str, resolved: bool) -> Plan {
    let mut op = ResolveReviewNotes::new(vec![id.to_string()]);
    op.resolved = Some(resolved);
    let summary = match resolved {
        true => "Resolved a review note",
        false => "Reopened a review note",
    };
    single(op, summary)
}

//! Zooms to a part of a clip's picture.

use std::sync::Arc;

use uncut_core::Timeline;
use uncut_core::clip_box::Rect;
use uncut_core::plan::ZoomTimes;
use uncut_model::Id;

use super::super::board::{Board, Clip, LaneKind};
use super::{Plan, Planned};

/// The project with all of a clip's picture, for whoever draws a part of it to zoom to.
pub fn unzoomed(timeline: Arc<Timeline>, id: &str) -> Arc<Timeline> {
    let board = Board::new(&timeline);
    let plan = board.desk().remove_zooms(id).map(Plan::from).ok();
    let whole = plan.and_then(|plan| plan.made(&board));
    whole.map_or(timeline, Arc::new)
}

pub fn zoom_to(board: &Board, id: &str, part: &Rect, frame: f64) -> Planned {
    let plan = board.desk().zoom_to(id, frame, part, &ZoomTimes::default());
    plan.map(Plan::from)
}

/// The clip that a zoom is for: the selected one, else the one that shows, on the main track first.
pub fn clip_to_zoom(board: &Board, selected: &[Id], frame: f64) -> Result<Id, String> {
    let check = |id: &Id| board.desk().check_zoom(id);
    let Some(first) = selected.first() else {
        let mut lanes: Vec<_> = board.lanes.iter().rev().collect();
        lanes.sort_by_key(|lane| lane.kind != LaneKind::Main);
        let mut clips = lanes.into_iter().flat_map(|lane| &lane.clips);
        let shown = |clip: &&Clip| clip.holds(frame) && check(&clip.item.id).is_ok();
        let clip = clips
            .find(shown)
            .ok_or("Put the playhead on a clip first")?;
        return Ok(clip.item.id.clone());
    };
    let clip = selected.iter().find(|id| check(id).is_ok());
    match clip {
        Some(clip) => Ok(clip.clone()),
        None => Err(check(first).err().unwrap_or_default()),
    }
}

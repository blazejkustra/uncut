//! What a press on the lanes turns into: a move, a trim, a marquee or a pan.

use gpui::{Modifiers, Pixels, Point, SharedString};
use uncut_model::Id;

use super::board::Board;
use super::geometry::{Box, Edge, Rows, Scale, clip_box};
use super::plan::{Drop, Plan, Planned, move_clips, trim};
use super::snap::Snap;
use crate::number;

/// The pointer has to go this far before a press becomes a drag.
pub const SLACK: f32 = 3.0;

pub enum Kind {
    Move { ids: Vec<Id> },
    Trim { id: Id, edge: Edge },
    Marquee { before: Vec<Id> },
    Pan,
}

pub struct Drag {
    pub kind: Kind,
    /// Where it began, in points of the whole timeline.
    pub from: (f64, f32),
    pub now: (f64, f32),
    pub pointer: Point<Pixels>,
    pub last: Point<Pixels>,
    pub is_real: bool,
    /// What a release without a drag selects.
    pub picks: Option<Id>,
    snap: Snap,
    pub plan: Option<Planned>,
}

/// The words beside the pointer during a drag.
pub struct Note {
    pub words: SharedString,
    pub length: Option<SharedString>,
    pub is_problem: bool,
}

impl Note {
    fn problem(reason: &str) -> Self {
        Self {
            words: reason.to_string().into(),
            length: None,
            is_problem: true,
        }
    }

    fn change(words: String, length: Option<String>) -> Self {
        Self {
            words: words.into(),
            length: length.map(SharedString::from),
            is_problem: false,
        }
    }
}

impl Drag {
    pub fn new(kind: Kind, from: (f64, f32), pointer: Point<Pixels>, snap: Snap) -> Self {
        Self {
            kind,
            from,
            now: from,
            pointer,
            last: pointer,
            is_real: false,
            picks: None,
            snap,
            plan: None,
        }
    }

    pub fn is_pan(&self) -> bool {
        matches!(self.kind, Kind::Pan)
    }

    pub fn has_moved(&self) -> bool {
        let far = |from: f32, now: f32| (now - from).abs() >= SLACK;
        far(0.0, (self.now.0 - self.from.0) as f32) || far(self.from.1, self.now.1)
    }

    pub fn plan_for(
        &self,
        board: &Board,
        rows: &Rows,
        scale: &Scale,
        modifiers: &Modifiers,
        linking: bool,
    ) -> Option<Planned> {
        let frames = (self.now.0 - self.from.0) / scale.per_frame;
        let solo = modifiers.alt || !linking;
        let free = Snap::off();
        let snap = match modifiers.platform {
            true => &free,
            false => &self.snap,
        };
        match &self.kind {
            Kind::Move { ids } => {
                let drop = match rows.at(self.now.1) {
                    Some(lane) => Drop::Lane(lane),
                    None if self.now.1 < 0.0 => Drop::Above,
                    None => Drop::Below,
                };
                Some(move_clips(board, ids, frames, drop, snap, solo))
            }
            Kind::Trim { id, edge } => Some(trim(board, id, *edge, frames, snap, solo)),
            Kind::Marquee { .. } | Kind::Pan => None,
        }
    }

    /// The clips a marquee touches, with those that were selected before it.
    pub fn caught(&self, board: &Board, rows: &Rows, scale: &Scale, linking: bool) -> Vec<Id> {
        let Kind::Marquee { before } = &self.kind else {
            return Vec::new();
        };
        let area = self.area(scale);
        let mut ids = before.clone();
        for (index, lane) in board.lanes.iter().enumerate() {
            for clip in &lane.clips {
                let is_caught = !clip.is_locked()
                    && clip.kind != super::board::ClipKind::Captions
                    && clip_box(rows.get(index), scale, clip.start, clip.duration).touches(&area);
                if !is_caught {
                    continue;
                }
                let picked = match linking {
                    true => board.with_mates(clip.id()),
                    false => vec![clip.item.id.clone()],
                };
                for id in picked {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
        }
        ids
    }

    /// The marquee, across as it shows and down over all lanes.
    pub fn area(&self, scale: &Scale) -> Box {
        let across = |x: f64| (x - scale.scroll) as f32;
        Box::between(
            (across(self.from.0), self.from.1),
            (across(self.now.0), self.now.1),
        )
    }

    pub fn note(&self, board: &Board) -> Option<Note> {
        let plan = match self.plan.as_ref()? {
            Ok(plan) => plan,
            Err(reason) => return Some(Note::problem(reason)),
        };
        match &self.kind {
            Kind::Trim { id, .. } => {
                let (before, after) =
                    (board.clip(id)?, plan.places.iter().find(|it| it.id == *id)?);
                let change = number::frames_change(after.duration - before.duration);
                let length = number::seconds(after.duration / board.fps);
                Some(Note::change(change, Some(length)))
            }
            Kind::Move { ids } => {
                let (id, before) = (ids.first()?, board.clip(ids.first()?)?);
                let after = plan.places.iter().find(|it| it.id == *id)?;
                let change = number::frames_change(after.start - before.start);
                Some(Note::change(change, None))
            }
            Kind::Marquee { .. } | Kind::Pan => None,
        }
    }

    pub fn good_plan(&self) -> Option<&Plan> {
        self.plan.as_ref()?.as_ref().ok()
    }

    /// The edge can't follow the pointer: the media, a neighbour or a fade ends there.
    pub fn is_stopped(&self, board: &Board, scale: &Scale) -> bool {
        let Kind::Trim { id, edge } = &self.kind else {
            return false;
        };
        let after = self
            .good_plan()
            .filter(|plan| plan.snapped.is_none())
            .and_then(|plan| plan.places.iter().find(|it| it.id == *id));
        let (Some(before), Some(after)) = (board.clip(id), after) else {
            return false;
        };
        let wanted = ((self.now.0 - self.from.0) / scale.per_frame).round();
        let longer = after.duration - before.duration;
        let moved = match edge {
            Edge::Start => -longer,
            Edge::End => longer,
        };
        moved != wanted
    }

    pub fn dragged(&self) -> &[Id] {
        match &self.kind {
            Kind::Move { ids } if self.is_real => ids,
            _ => &[],
        }
    }
}

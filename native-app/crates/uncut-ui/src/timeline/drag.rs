//! What a press on the lanes turns into: a move, a trim, a marquee or a pan.

use std::sync::Arc;

use gpui::{Modifiers, Pixels, Point, SharedString};
use uncut_model::Id;

use super::board::{Board, LaneKind};
use super::curves::{Axis, Curve, Knot};
use super::cuts::told;
use super::geometry::{Box, Edge, Rows, Scale, clip_box};
use super::plan::{
    Along, Copied, Drop, Plan, Planned, Snap, move_clips, move_knot, paste, roll, slip_by_drag,
    trim,
};
use super::sound_line::Hold;
use super::zooms::HeldZoom;
use crate::number;
use crate::session::Pick;
use crate::slip::{cut_of, ends_of};
use crate::stills::Pair;

/// The pointer has to go this far before a press becomes a drag.
pub const SLACK: f32 = 3.0;

pub enum Kind {
    Move {
        ids: Vec<Id>,
    },
    /// Drags copies and leaves the clips where they are.
    Copy {
        copied: Vec<Copied>,
        start: f64,
        end: f64,
    },
    Trim {
        id: Id,
        edge: Edge,
    },
    /// Other frames of the clip's media, in the same place.
    Slip {
        id: Id,
        words: String,
    },
    /// The cut at the end of an item.
    Roll {
        id: Id,
        words: String,
    },
    /// A key of a curve, with ⇧ only across and with ⌥ as a copy.
    Key {
        id: Id,
        curve: Curve,
        knot: Knot,
        axis: Axis,
        /// The frame of the item and the value it goes to.
        to: (f64, f64),
    },
    /// The length of the transition into an item.
    Stretch {
        id: Id,
    },
    Sound(Hold),
    Zoom(HeldZoom),
    Marquee {
        before: Vec<Id>,
    },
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
    /// What a release without a drag selects, when the press left the selection for later.
    pub picks: Option<(Id, Pick)>,
    /// Without a drag it adds a volume key where the press was.
    pub adds_key: bool,
    snap: Option<Snap>,
    pub plan: Option<Planned>,
}

/// The words beside the pointer during a drag.
pub struct Note {
    pub words: SharedString,
    pub length: Option<SharedString>,
    pub is_problem: bool,
}

impl Note {
    pub fn problem(reason: &str) -> Self {
        Self {
            words: reason.to_string().into(),
            length: None,
            is_problem: true,
        }
    }

    pub fn change(words: String, length: Option<String>) -> Self {
        Self {
            words: words.into(),
            length: length.map(SharedString::from),
            is_problem: false,
        }
    }
}

impl Kind {
    pub fn copy(board: &Board, ids: &[Id]) -> Self {
        let clips = || ids.iter().filter_map(|id| board.clip(id));
        Self::Copy {
            copied: board.desk().copy(ids),
            start: clips().map(|clip| clip.start).fold(f64::INFINITY, f64::min),
            end: clips().map(|clip| clip.end()).fold(0.0, f64::max),
        }
    }
}

fn shows_pictures(board: &Board, id: &str) -> bool {
    let lane = board.lane_of(id);
    lane.is_some_and(|lane| matches!(lane.kind, LaneKind::Main | LaneKind::Picture))
}

/// Where the pointer holds something, over the lanes or beside them.
pub fn drop_at(rows: &Rows, y: f32) -> Drop {
    match rows.at(y) {
        Some(lane) => Drop::Lane(lane),
        None if y < 0.0 => Drop::Above,
        None => Drop::Below,
    }
}

impl Drag {
    pub fn new(kind: Kind, from: (f64, f32), pointer: Point<Pixels>, snap: Option<Snap>) -> Self {
        Self {
            kind,
            from,
            now: from,
            pointer,
            last: pointer,
            is_real: false,
            picks: None,
            adds_key: false,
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
        &mut self,
        board: &Board,
        rows: &Rows,
        scale: &Scale,
        modifiers: &Modifiers,
        linking: bool,
    ) -> Option<Planned> {
        let frames = (self.now.0 - self.from.0) / scale.per_frame;
        if let Kind::Key { .. } = self.kind {
            return self.plan_key(board, frames, modifiers);
        }
        if let Kind::Sound(hold) = &mut self.kind {
            let down = self.now.1 - self.from.1;
            return Some(hold.plan(board, (frames, down), modifiers));
        }
        if let Kind::Slip { .. } | Kind::Roll { .. } = self.kind {
            return self.slide(board, frames, modifiers.alt || !linking);
        }
        let along = Along {
            mates: linking && !modifiers.alt,
            overlays: linking,
        };
        let snap = self.snap.as_ref().filter(|_| !modifiers.platform);
        match &self.kind {
            Kind::Move { ids } => {
                let drop = drop_at(rows, self.now.1);
                Some(move_clips(board, ids, frames, drop, snap, !along.mates))
            }
            Kind::Copy { copied, start, end } => {
                let at = (start + frames.round()).max(0.0);
                let hit = snap.and_then(|snap| snap.nearest([at, at + end - start]));
                let at = (at + hit.map_or(0.0, |hit| hit.shift)).max(0.0);
                Some(paste(board, copied, at).map(|plan| Plan {
                    snapped: hit.map(|hit| hit.at),
                    ..plan
                }))
            }
            Kind::Trim { id, edge } => Some(trim(board, id, *edge, frames, snap, along)),
            Kind::Stretch { id } => {
                let to = self.now.0 / scale.per_frame;
                Some(board.desk().stretch_transition(id, to).map(Plan::from))
            }
            Kind::Zoom(held) => Some(held.plan(board, frames, snap)),
            Kind::Slip { .. } | Kind::Roll { .. } | Kind::Key { .. } => None,
            Kind::Sound(_) | Kind::Marquee { .. } | Kind::Pan => None,
        }
    }

    fn slide(&mut self, board: &Board, frames: f64, solo: bool) -> Option<Planned> {
        let (slid, words) = match &mut self.kind {
            Kind::Slip { id, words } => (slip_by_drag(board, id, frames, solo), words),
            Kind::Roll { id, words } => (roll(board, id, frames, solo), words),
            _ => return None,
        };
        *words = slid.words;
        Some(slid.plan)
    }

    /// The two frames that say where a slip or a roll goes.
    pub fn pair(&self, board: &Arc<Board>) -> Option<Pair> {
        let ops = self
            .good_plan()
            .map_or_else(Vec::new, |plan| plan.ops.clone());
        match &self.kind {
            Kind::Slip { id, .. } if shows_pictures(board, id) => ends_of(board, id, ops),
            Kind::Roll { id, .. } if shows_pictures(board, id) => cut_of(board, id, ops),
            _ => None,
        }
    }

    fn plan_key(&mut self, board: &Board, frames: f64, modifiers: &Modifiers) -> Option<Planned> {
        let down = self.now.1 - self.from.1;
        let snap = self.snap.as_ref().filter(|_| !modifiers.platform);
        let Kind::Key {
            id,
            curve,
            knot,
            axis,
            to,
        } = &mut self.kind
        else {
            return None;
        };
        let clip = board.clip(id)?;
        let at = clip.start + knot.frame + frames.round();
        let hit = snap.and_then(|snap| snap.nearest([at]));
        let local = at + hit.map_or(0.0, |hit| hit.shift) - clip.start;
        to.0 = local.clamp(0.0, clip.duration - 1.0);
        to.1 = match modifiers.shift || down.abs() <= SLACK {
            true => knot.value,
            false => curve.allowed(axis.moved(knot.value, down)),
        };
        let plan = move_knot(board, id, *curve, knot.frame, *to, modifiers.alt);
        Some(plan.map(|plan| Plan {
            snapped: hit.map(|hit| hit.at),
            ..plan
        }))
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
            Kind::Slip { words, .. } | Kind::Roll { words, .. } => {
                Some(Note::change(words.clone(), None))
            }
            Kind::Copy { copied, .. } => {
                let words = match copied.len() {
                    1 => "Copy".to_string(),
                    count => format!("Copy {count} items"),
                };
                let first = plan.ghosts.first()?;
                let at = number::timecode_text(first.start, board.fps);
                Some(Note::change(words, Some(at)))
            }
            Kind::Key { curve, to, .. } => {
                let at = number::seconds(to.0 / board.fps);
                Some(Note::change(curve.words(to.1), Some(at)))
            }
            Kind::Stretch { id } => {
                let made = plan.made(board).map(|timeline| Board::new(&timeline));
                let clip = made.as_ref().unwrap_or(board).clip(id)?;
                let transition = clip.item.transition_in.as_ref()?;
                let words = told(&transition.module, transition.duration, board.fps);
                Some(Note::change(words, None))
            }
            Kind::Zoom(held) => held.note(board, plan),
            Kind::Sound(hold) => Some(Note::change(hold.words.clone(), None)),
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

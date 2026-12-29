//! The sequences that the window has opened: the timeline of the innermost one stands in place of
//! the film's, and what is edited in it goes to the film.

use std::sync::Arc;

use gpui::{Context, SharedString};
use uncut_core::Timeline;
use uncut_core::inside::{Opened, in_film, inner_film, still_there};
use uncut_model::{Frame, Id};

use super::ahead::State;
use super::{Entered, Session};
use crate::timeline::plan::{Plan, Planned};

/// An opened sequence.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Level {
    pub opened: Opened,
    /// Where the playhead was in the timeline around it.
    pub came_from: Frame,
}

impl Session {
    /// Reads the opened sequence from the project as it is now, and leaves those that are gone.
    pub(super) fn look_inside(&mut self, cx: &mut Context<Self>) {
        let Some(film) = self.film().map(|film| film.board.project.clone()) else {
            return;
        };
        let left = still_there(&film, &self.opened_ones());
        let gone = self.levels.drain(left..).next();
        let innermost = self.levels.last();
        let sequence = innermost.and_then(|level| film.sequence(&level.opened.sequence));
        self.inside = sequence.map(|sequence| {
            let film = Arc::new(inner_film(&film, sequence));
            State::new(Timeline::new(&film))
        });
        if let Some(inside) = &self.inside {
            self.names.learn(&inside.board);
        }
        if let Some(gone) = gone {
            self.draft = None;
            cx.emit(Entered {
                frame: gone.came_from,
            });
        }
    }

    /// The names of the opened sequences, the outermost first.
    pub fn opened(&self) -> Vec<SharedString> {
        let film = self.film().map(|film| &film.board.project);
        let sequences = self.levels.iter().filter_map(|level| {
            let sequence = film?.sequence(&level.opened.sequence)?;
            Some(SharedString::from(sequence.name.clone()))
        });
        sequences.collect()
    }

    /// The opened sequences and what plays them, the outermost first.
    pub fn opened_ones(&self) -> Vec<Opened> {
        self.levels.iter().map(|it| it.opened.clone()).collect()
    }

    pub fn is_inside(&self) -> bool {
        !self.levels.is_empty()
    }

    /// Shows the timeline of the sequence that an item plays. `frame`: where the playhead is.
    pub fn enter(&mut self, item: &str, frame: f64, cx: &mut Context<Self>) {
        let board = self.kept_board();
        let Some(clip) = board.as_ref().and_then(|board| board.clip(item)) else {
            return;
        };
        let Some(sequence) = clip.item.sequence.clone() else {
            return;
        };
        let local = (frame - clip.start).max(0.0).min(clip.duration - 1.0);
        let inner = local + clip.item.in_frame.unwrap_or(0.0);
        self.levels.push(Level {
            opened: Opened {
                item: item.to_owned(),
                sequence,
            },
            came_from: frame,
        });
        self.go_to_level(Vec::new(), inner, cx);
    }

    /// Goes back to the timeline around the opened sequence, with what plays it selected.
    pub fn leave(&mut self, frame: f64, cx: &mut Context<Self>) {
        let Some(level) = self.levels.pop() else {
            return;
        };
        self.look_inside(cx);
        let board = self.kept_board();
        let clip = board
            .as_ref()
            .and_then(|board| board.clip(&level.opened.item));
        let outer = clip.map_or(level.came_from, |clip| {
            let local = frame - clip.item.in_frame.unwrap_or(0.0);
            clip.start + local.max(0.0).min(clip.duration - 1.0)
        });
        self.go_to_level(vec![level.opened.item], outer, cx);
    }

    /// Leaves every sequence for a frame of the film. False in the film already.
    pub fn back_to_film(&mut self, frame: f64, cx: &mut Context<Self>) -> bool {
        let was_inside = self.is_inside();
        if was_inside {
            self.levels.clear();
            self.go_to_level(Vec::new(), frame, cx);
        }
        was_inside
    }

    fn go_to_level(&mut self, selected: Vec<Id>, frame: f64, cx: &mut Context<Self>) {
        self.look_inside(cx);
        self.draft = None;
        self.selected = selected;
        (self.gap, self.cut) = (None, None);
        cx.emit(Entered { frame });
        cx.notify();
    }

    /// A plan made in an opened sequence as the edit of the film that does it.
    pub(super) fn for_film(&self, plan: Plan) -> Planned {
        let (Some(inside), Some(film)) = (&self.inside, self.film()) else {
            return Ok(plan);
        };
        if plan.ops.is_empty() {
            return Ok(plan);
        }
        let film = &film.board;
        let after = inside.board.desk().draft(&plan.ops)?;
        let ops = in_film(&film.project, &self.opened_ones(), &plan.ops, &after)?;
        let plan = Plan {
            ops,
            places: Vec::new(),
            ..plan
        };
        let plan = match self.overlays_follow {
            true => plan.with_overlays(film),
            false => plan,
        };
        Ok(plan.with_marks(film))
    }
}

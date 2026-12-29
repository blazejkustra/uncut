//! What a press does on a cut, on a transition and on the volume line of a sound.

use gpui::{App, Context, Modifiers, MouseDownEvent, Pixels, Point, Window};
use uncut_model::Id;

use super::Lanes;
use crate::session::Pick;
use crate::timeline::board::Board;
use crate::timeline::cuts::{cut_beside, is_near_cut};
use crate::timeline::drag::{Drag, Kind};
use crate::timeline::geometry::{Edge, Target, target_at};
use crate::timeline::sound_line::{Hold, Part, add_key};

impl Lanes {
    /// What is under a point. The volume line of a sound is there once the sound is selected.
    pub(super) fn target(&self, at: Point<Pixels>, board: &Board, cx: &App) -> Target {
        let (x, y) = self.local(at, cx);
        let target = target_at(board, &self.rows(board, cx), &self.scale(cx), x, y);
        let Target::Sound { lane, clip, part } = target else {
            return target;
        };
        let id = &board.lanes[lane].clips[clip].item.id;
        let is_selected = self.models.session.read(cx).selected.contains(id);
        match part {
            Part::Line if !is_selected => Target::Clip { lane, clip },
            _ => target,
        }
    }

    /// An edge of a transition takes hold of its length, the rest of it of the cut below.
    pub(super) fn press_transition(
        &mut self,
        board: &Board,
        (lane, clip): (usize, usize),
        is_edge: bool,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let clips = &board.lanes[lane].clips;
        let id = clips[clip].item.id.clone();
        let from = self.content(event.position, cx);
        let before = clip
            .checked_sub(1)
            .map(|index| clips[index].item.id.clone());
        let kind = match before.filter(|_| !is_edge) {
            Some(before) => Kind::Roll {
                id: before,
                words: String::new(),
            },
            None => Kind::Stretch { id: id.clone() },
        };
        self.drag = Some(Drag::new(kind, from, event.position, None));
        self.choose_cut(id, cx);
    }

    fn choose_cut(&self, id: Id, cx: &mut Context<Self>) {
        self.models
            .session
            .update(cx, |session, cx| session.set_cut(Some(id), cx));
    }

    /// A click on the edge of a clip, where another one begins, means the cut.
    pub(super) fn click_edge(&self, board: &Board, id: &str, edge: Edge, cx: &mut Context<Self>) {
        let Some(clip) = board.clip(id) else { return };
        let Some(drag) = self.pressed_at else { return };
        let x = self.local(drag, cx).0;
        if is_near_cut(&self.scale(cx), clip, edge, x)
            && let Some(cut) = cut_beside(board, clip, edge)
        {
            self.choose_cut(cut, cx);
        }
    }

    pub(super) fn press_sound(
        &mut self,
        board: &Board,
        (lane, clip): (usize, usize),
        part: Part,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let clip = &board.lanes[lane].clips[clip];
        let id = &clip.item.id;
        if !self.models.session.read(cx).selected.contains(id) {
            self.models
                .session
                .update(cx, |session, cx| session.select(id, Pick::Only, false, cx));
        }
        let row = self.rows(board, cx).get(lane);
        let hold = Hold::new(clip, part, row, &self.scale(cx));
        let from = self.content(event.position, cx);
        self.drag = Some(Drag::new(Kind::Sound(hold), from, event.position, None));
    }

    /// A click on the line of a selected sound selects just that sound.
    pub(super) fn click_sound(&self, hold: &Hold, cx: &mut Context<Self>) {
        if hold.part == Part::Line {
            let solo = !self.models.stage.read(cx).linking;
            self.models.session.update(cx, |session, cx| {
                session.select(&hold.id, Pick::Only, solo, cx);
            });
        }
    }

    pub(super) fn add_volume_key(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Some(board)) = (self.pressed_at, self.board(cx)) else {
            return;
        };
        let Target::Sound { lane, clip, .. } = self.target(at, &board, cx) else {
            return;
        };
        let id = board.lanes[lane].clips[clip].id();
        let frame = self.scale(cx).frame(self.local(at, cx).0);
        self.models.session.update(cx, |session, cx| {
            session.edit(add_key(&board, id, frame), window, cx);
        });
    }
}

/// ⌥ on the volume line.
pub(super) fn is_key_press(target: &Target, keys: &Modifiers) -> bool {
    let is_line = matches!(
        target,
        Target::Sound {
            part: Part::Line,
            ..
        }
    );
    is_line && keys.alt && !keys.shift && !keys.platform
}

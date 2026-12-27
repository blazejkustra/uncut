//! What a press does on a cut, on a transition and on the volume line of a sound.

use gpui::{Context, MouseDownEvent, Window};
use uncut_model::Id;

use super::Lanes;
use crate::session::Pick;
use crate::timeline::board::Board;
use crate::timeline::cuts::{cut_beside, is_near_cut};
use crate::timeline::drag::{Drag, Kind};
use crate::timeline::geometry::Edge;
use crate::timeline::sound_line::{Hold, Part, add_key};

impl Lanes {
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

    /// Without a drag a press on the line adds a key there.
    pub(super) fn click_sound(&self, hold: &Hold, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Part::Line) = (self.pressed_at, hold.part) else {
            return;
        };
        let frame = self.scale(cx).frame(self.local(at, cx).0);
        self.models.session.update(cx, |session, cx| {
            if let Some(board) = session.kept_board() {
                session.edit(add_key(&board, &hold.id, frame), window, cx);
            }
        });
    }
}

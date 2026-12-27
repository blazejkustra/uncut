//! Where the Blade would cut: a line under the pointer, on a snap target near it.

use gpui::{App, Bounds, Context, Modifiers, Pixels, Point, Window, fill, point, px, size};
use uncut_core::plan::{SnappedFrame, blade_frame};

use super::Lanes;
use crate::stage::Tool;
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::geometry::Target;
use crate::timeline::overlay::Overlay;
use crate::timeline::plan::blade;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub lane: usize,
    pub clip: usize,
    pub at: SnappedFrame,
    is_refused: bool,
}

#[derive(Clone, Copy)]
pub struct Hand {
    pub at: Point<Pixels>,
    /// Of snap targets.
    pub is_free: bool,
    pub solo: bool,
}

impl Lanes {
    pub(super) fn hand(&self, at: Point<Pixels>, keys: &Modifiers, cx: &App) -> Hand {
        Hand {
            at,
            is_free: keys.platform,
            solo: keys.alt || !self.models.stage.read(cx).linking,
        }
    }

    fn cut_at(&self, board: &Board, hand: Hand, cx: &App) -> Option<Cut> {
        let (lane, clip) = match self.target(hand.at, board, cx) {
            Target::Clip { lane, clip }
            | Target::Trim { lane, clip, .. }
            | Target::Sound { lane, clip, .. }
            | Target::Drift { lane, clip }
            | Target::Transition { lane, clip, .. } => (lane, clip),
            _ => return None,
        };
        let it = &board.lanes[lane].clips[clip];
        let is_inside = |frame: f64| it.start < frame && frame < it.end();
        let snap = self.snap(board, std::slice::from_ref(&it.item.id), cx);
        let snap = snap.filter(|_| !hand.is_free).map(|mut snap| {
            snap.targets.retain(|target| is_inside(*target));
            snap
        });
        let frame = self.scale(cx).frame(self.local(hand.at, cx).0);
        let at = blade_frame(frame, snap.as_ref());
        Some(Cut {
            lane,
            clip,
            at,
            is_refused: blade(board, it.id(), at.frame, hand.solo).is_err(),
        })
    }

    pub(super) fn hover_blade(&mut self, hand: Option<Hand>, cx: &mut Context<Self>) {
        let hand = hand.filter(|_| self.models.stage.read(cx).tool == Tool::Blade);
        let board = self.board(cx);
        let cut = hand
            .zip(board)
            .and_then(|(hand, board)| self.cut_at(&board, hand, cx));
        if cut != self.blade {
            self.blade = cut;
            cx.notify();
        }
    }

    pub(super) fn press_blade(
        &self,
        board: &Board,
        hand: Hand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cut) = self.cut_at(board, hand, cx) else {
            return;
        };
        let clip = &board.lanes[cut.lane].clips[cut.clip];
        let plan = blade(board, clip.id(), cut.at.frame, hand.solo);
        self.models.session.update(cx, |session, cx| {
            session.edit(plan, window, cx);
        });
    }
}

impl Overlay<'_> {
    /// Over the lane where the cut would be, over all of them where it sticks to something.
    pub fn blade(&self, cut: &Cut, window: &mut Window) {
        let x = self.area.left() + px(self.scale.x(cut.at.frame));
        let (top, height) = self.rows.get(cut.lane);
        let top = self.area.top() + px(top - self.scroll_y);
        let line = Bounds::new(point(x, top), size(px(1.0), px(height)));
        let colour = match cut.is_refused {
            true => theme::WARNING,
            false => theme::WHITE,
        };
        window.paint_quad(fill(line, colour));
        if let Some(frame) = cut.at.snap_at {
            self.stuck(frame, window);
        }
    }
}

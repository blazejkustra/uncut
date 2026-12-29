//! Something new on the timeline is scrolled into view.

use std::sync::Arc;

use gpui::Context;

use super::Lanes;

impl Lanes {
    pub(super) fn welcome(&mut self, cx: &mut Context<Self>) {
        let session = self.models.session.read(cx);
        let board = session.kept_board();
        let before = std::mem::replace(&mut self.known, board.clone());
        let (Some(before), Some(board)) = (before, board) else {
            return;
        };
        if Arc::ptr_eq(&before, &board) {
            return;
        }
        let is_new = |id: &&String| before.clip(id).is_none() && board.clip(id).is_some();
        let Some(new) = session.selected.iter().find(is_new).cloned() else {
            return;
        };
        self.models
            .stage
            .update(cx, |stage, cx| stage.show_item(&board, &new, cx));
    }
}

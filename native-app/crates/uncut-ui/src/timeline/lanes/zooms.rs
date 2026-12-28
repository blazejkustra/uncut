//! What a press does on the zoom of a clip.

use gpui::{Context, MouseDownEvent, Window};
use uncut_model::Id;

use super::Lanes;
use crate::menus::zoom_menu;
use crate::parts::Popups;
use crate::session::Pick;
use crate::shell::draw_zoom;
use crate::timeline::board::Board;
use crate::timeline::drag::{Drag, Kind};
use crate::timeline::plan::Plan;
use crate::timeline::zooms::{HeldZoom, ZoomPart};

impl Lanes {
    /// Takes hold of a zoom, or takes it away with its cross. A second click draws its part anew.
    pub(super) fn press_zoom(
        &mut self,
        board: &Board,
        (lane, clip): (usize, usize),
        (index, part): (usize, ZoomPart),
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clip = &board.lanes[lane].clips[clip];
        let zooms = board.desk().zooms(&clip.item);
        let Some(zoom) = zooms.get(index) else { return };
        let id = clip.item.id.clone();
        self.pick_zoom(&id, index, cx);
        if part == ZoomPart::Remove {
            let plan = board.desk().remove_zoom(&id, index).map(Plan::from);
            self.models
                .session
                .update(cx, |session, cx| session.edit(plan, window, cx));
            return;
        }
        if event.click_count == 2 {
            self.show_zoom(&id, index, cx);
            draw_zoom(&self.models, window, cx);
            return;
        }
        let snap = self.snap(board, &[], cx).map(|mut snap| {
            let own = [clip.start + zoom.from, clip.start + zoom.end()];
            snap.targets.retain(|target| !own.contains(target));
            snap
        });
        let kind = Kind::Zoom(HeldZoom::new(clip, zoom, index, part));
        let from = self.content(event.position, cx);
        self.drag = Some(Drag::new(kind, from, event.position, snap));
    }

    fn pick_zoom(&self, id: &Id, index: usize, cx: &mut Context<Self>) {
        self.models
            .session
            .update(cx, |session, cx| session.select(id, Pick::Only, false, cx));
        let picked = Some((id.clone(), index));
        self.models
            .stage
            .update(cx, |stage, cx| stage.pick_zoom(picked, cx));
    }

    /// Goes to where a zoom has arrived.
    pub(super) fn show_zoom(&self, id: &Id, index: usize, cx: &mut Context<Self>) {
        let Some(board) = self.board(cx) else { return };
        let Some(clip) = board.clip(id) else { return };
        if let Some(zoom) = board.desk().zooms(&clip.item).get(index) {
            let frame = clip.start + zoom.held;
            self.models
                .transport
                .update(cx, |transport, cx| transport.seek(frame, cx));
        }
    }

    pub(super) fn open_zoom_menu(
        &self,
        board: &Board,
        (lane, clip): (usize, usize),
        index: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = board.lanes[lane].clips[clip].item.id.clone();
        self.pick_zoom(&id, index, cx);
        self.show_zoom(&id, index, cx);
        let entries = zoom_menu(&self.models, cx);
        Popups::menu_of("Zoom", event.position, entries, window, cx);
    }
}

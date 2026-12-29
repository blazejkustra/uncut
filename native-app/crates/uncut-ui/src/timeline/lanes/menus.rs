//! The menus of the lanes, for the pointer and for the keyboard.

use gpui::{Context, MouseDownEvent, Window, point, px};

use super::Lanes;
use crate::menus::{On, clip_menu, cut_menu, lane_menu, open_selection_menu, open_sequence};
use crate::parts::Popups;
use crate::session::Pick;
use crate::timeline::board::{Board, ClipKind};
use crate::timeline::geometry::{Target, clip_box};

impl Lanes {
    /// Goes into a sequence, or shows which part of its media a clip plays.
    pub(super) fn open_clip(&self, board: &Board, id: &str, cx: &mut Context<Self>) -> bool {
        let clip = board.clip(id);
        if clip.is_some_and(|clip| clip.kind == ClipKind::Nested) {
            open_sequence(&self.models, id, cx);
            return true;
        }
        self.models.slip.update(cx, |slip, cx| slip.open(id, cx))
    }

    /// The menu of what is selected, at the first item, or of the playhead's moment.
    pub fn open_selection_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.board(cx) else { return };
        let (rows, scale) = (self.rows(&board, cx), self.scale(cx));
        let area = self.bounds.get();
        let selected = self.models.session.read(cx).selected.first();
        let (x, y) = match selected.and_then(|id| board.find(id)) {
            Some(at) => {
                let clip = board.at(at);
                let place = clip_box(rows.get(at.lane), &scale, clip.start, clip.duration);
                (place.x + (place.w / 2.0).min(24.0), place.y + place.h - 4.0)
            }
            None => (scale.x(self.models.transport.read(cx).frame()), 8.0),
        };
        let down = y - self.models.stage.read(cx).scroll_y;
        let inside = point(
            px(x).clamp(px(0.0), area.size.width),
            px(down).clamp(px(0.0), area.size.height),
        );
        open_selection_menu(area.origin + inside, &self.models, window, cx);
    }

    pub(super) fn open_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.skim(None, cx);
        let Some(board) = self.board(cx) else { return };
        let session = self.models.session.clone();
        match self.target(event.position, &board, cx) {
            Target::Curve { lane, row, key } => {
                self.open_curve_menu(&board, (lane, row), key, event, window, cx);
            }
            Target::Clip { lane, clip }
            | Target::Trim { lane, clip, .. }
            | Target::Sound { lane, clip, .. }
            | Target::Drift { lane, clip }
            | Target::Mark { lane, clip, .. } => {
                let clip = &board.lanes[lane].clips[clip];
                let id = clip.item.id.clone();
                self.models
                    .stage
                    .update(cx, |stage, cx| stage.pick_key(None, cx));
                if !session.read(cx).selected.contains(&id) {
                    session.update(cx, |session, cx| session.select(&id, Pick::Only, false, cx));
                }
                let on = On::here(&self.models, cx).at(event.position).item(&id);
                let entries = clip_menu(on, &self.models, cx);
                Popups::menu_of(clip.name.clone(), event.position, entries, window, cx);
            }
            Target::Zoom {
                lane, clip, zoom, ..
            } => {
                self.open_zoom_menu(&board, (lane, clip), zoom, event, window, cx);
            }
            Target::Transition { lane, clip, .. } => {
                let id = board.lanes[lane].clips[clip].item.id.clone();
                session.update(cx, |session, cx| session.set_cut(Some(id.clone()), cx));
                let entries = cut_menu(&id, &self.models, cx);
                Popups::menu_of("Transition", event.position, entries, window, cx);
            }
            Target::Empty { lane } => {
                let frame = self.scale(cx).frame(self.local(event.position, cx).0);
                let gap = lane.and_then(|lane| board.gap_at(lane, frame));
                session.update(cx, |session, cx| session.set_gap(gap, cx));
                let on = On {
                    frame: frame.round().max(0.0),
                    track: lane.map(|lane| board.lanes[lane].track.id.clone()),
                    ..On::here(&self.models, cx).at(event.position)
                };
                let entries = lane_menu(on, &self.models, cx);
                Popups::menu_of("Timeline", event.position, entries, window, cx);
            }
        }
    }
}

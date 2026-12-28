//! Scrolling and zooming the lanes.

use gpui::{Context, PinchEvent, ScrollEvent, px};

use super::Lanes;

impl Lanes {
    pub(super) fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(16.0));
        let (across, down) = (f32::from(delta.x), f32::from(delta.y));
        let Some(board) = self.board(cx) else { return };
        let lanes = self.rows(&board, cx).total();
        let x = self.local(event.position, cx).0;
        let lane = self.rows(&board, cx).at(self.local(event.position, cx).1);
        let lane = lane.filter(|_| event.modifiers.alt && !event.modifiers.platform);
        if let Some(lane) = lane {
            let lane = &board.lanes[lane];
            self.models.stage.update(cx, |stage, cx| {
                stage.grow_lane(lane.id(), lane.kind, down / 4.0, cx);
            });
            return;
        }
        self.models.stage.update(cx, |stage, cx| {
            if event.modifiers.platform {
                let factor = (f64::from(down).clamp(-200.0, 200.0) * 0.006).exp();
                stage.zoom_to(stage.scale().per_frame * factor, x, cx);
            } else if event.modifiers.shift && across == 0.0 {
                stage.scroll_by(f64::from(-down), 0.0, lanes, cx);
            } else {
                stage.scroll_by(f64::from(-across), -down, lanes, cx);
            }
        });
    }

    pub(super) fn pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        let x = self.local(event.position, cx).0;
        self.models.stage.update(cx, |stage, cx| {
            let factor = f64::from(1.0 + event.delta).clamp(0.5, 2.0);
            stage.zoom_to(stage.scale().per_frame * factor, x, cx);
        });
    }
}

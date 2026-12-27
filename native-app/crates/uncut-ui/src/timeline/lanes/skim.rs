//! The preview shows the frame under the pointer while it moves over the lanes.

use gpui::{Context, Pixels, Point};

use super::Lanes;
use crate::preferences::preferences;

impl Lanes {
    pub(super) fn skim(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let transport = self.models.transport.read(cx);
        let can_skim = preferences(cx).skimming
            && !transport.is_playing()
            && !self.models.popups.read(cx).is_open();
        let last = transport.end() - 1.0;
        let frame = at.filter(|_| can_skim).map(|at| {
            let x = self.local(at, cx).0;
            self.scale(cx).frame(x).floor()
        });
        let frame = frame.filter(|frame| *frame <= last);
        let was_skimming = std::mem::replace(&mut self.skims, frame.is_some());
        if frame.is_some() || was_skimming {
            self.models
                .transport
                .update(cx, |transport, cx| transport.skim(frame, cx));
        }
    }
}

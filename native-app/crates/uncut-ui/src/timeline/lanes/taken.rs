//! What the lanes do with things that are dragged onto them from elsewhere.

use gpui::{Context, ExternalPaths, MouseMoveEvent, Window};
use uncut_protocol::{DropPlace, Import};

use super::{Lanes, import_files, names_of};
use crate::parts::go_home;
use crate::preferences::new_lengths;
use crate::shell::{import_this_link, link_of};
use crate::sounds::Goes;
use crate::timeline::board::LaneKind;
use crate::timeline::drag::drop_at;
use crate::timeline::incoming::{Incoming, SoundDrag, What};

impl Lanes {
    /// Something from elsewhere is held over the lanes, or left them.
    pub(super) fn bring(&mut self, what: What, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.bounds.get().contains(&event.position) {
            self.leave(cx);
            return;
        }
        let Some(board) = self.board(cx) else { return };
        let (x, y) = self.local(event.position, cx);
        let drop = drop_at(&self.rows(&board, cx), y);
        let snap = match event.modifiers.platform {
            true => None,
            false => self.snap(&board, &[], cx),
        };
        let plan = what.plan(
            &board,
            new_lengths(cx),
            self.scale(cx).frame(x),
            drop,
            snap.as_ref(),
        );
        self.models.session.update(cx, |session, cx| {
            session.preview(plan.as_ref().ok(), cx);
        });
        self.incoming = Some(Incoming {
            carried: what,
            pointer: event.position,
            drop,
            plan: Some(plan),
        });
        cx.notify();
    }

    pub(super) fn leave(&mut self, cx: &mut Context<Self>) {
        if self.incoming.take().is_some() {
            let session = self.models.session.clone();
            session.update(cx, |session, cx| session.preview(None, cx));
            cx.notify();
        }
    }

    pub(super) fn take_planned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let plan = self.incoming.take().and_then(|incoming| incoming.plan);
        if let Some(plan) = plan {
            let session = self.models.session.clone();
            session.update(cx, |session, cx| session.edit(plan, window, cx));
        }
        go_home(window, cx);
        cx.notify();
    }

    /// The sound is copied into the project first, then it lands where it was let go.
    pub(super) fn take_sound(
        &mut self,
        drag: &SoundDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Incoming {
            drop,
            plan: Some(plan),
            ..
        }) = self.incoming.take()
        else {
            return;
        };
        let session = self.models.session.clone();
        match plan {
            Ok(plan) => {
                session.update(cx, |session, cx| session.preview(None, cx));
                let start = plan.ghosts.first().map(|ghost| ghost.start);
                if let Some(start) = start {
                    let goes = Goes::ToLane { start, drop };
                    self.models.sounds.update(cx, |sounds, cx| {
                        sounds.add(&drag.sound, goes, window, cx);
                    });
                }
            }
            problem => session.update(cx, |session, cx| session.edit(problem, window, cx)),
        }
        go_home(window, cx);
        cx.notify();
    }

    pub(super) fn take_files(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.local(window.mouse_position(), cx);
        let snapped = self.incoming.take();
        let snapped = snapped.and_then(|incoming| incoming.good_plan()?.snapped);
        let frame = snapped.unwrap_or_else(|| self.scale(cx).frame(at.0).round());
        let lane = self.board(cx).and_then(|board| {
            let lane = &board.lanes[self.rows(&board, cx).at(at.1)?];
            (lane.kind != LaneKind::Text).then(|| lane.track.id.clone())
        });
        let place = Some(DropPlace { frame, track: lane });
        self.models
            .session
            .update(cx, |session, cx| session.preview(None, cx));
        if let Some(link) = link_of(paths) {
            import_this_link(&self.models, &link, place, window, cx);
        } else {
            let import = Import {
                paths: names_of(paths),
                drop: place,
            };
            import_files(&self.models, import, window, cx);
        }
        cx.notify();
    }
}

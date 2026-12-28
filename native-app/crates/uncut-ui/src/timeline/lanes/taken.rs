//! What the lanes do with things that are dragged onto them from elsewhere.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui::{App, Context, ExternalPaths, MouseMoveEvent, Window};
use uncut_model::Id;
use uncut_protocol::{DropPlace, Import};

use super::{Lanes, import_from_this_mac, names_of};
use crate::away;
use crate::parts::{Popups, Toast, go_home};
use crate::preferences::new_lengths;
use crate::shell::{import_this_link, link_of};
use crate::sounds::Goes;
use crate::timeline::applied::Applied;
use crate::timeline::cuts::{cut_near, put_on_cut};
use crate::timeline::drag::drop_at;
use crate::timeline::incoming::{Incoming, SoundDrag, What};
use crate::timeline::plan::{drop_several, media_lane};

const TO_THE_MEDIA: &str = "The files go to the media. Drag them from there into the sequence.";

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
        let plan = plan.and_then(|plan| plan.with_locked_mates(&board));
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
        if let Some(incoming) = self.incoming.take() {
            let cut = self.refused_cut(&incoming, cx);
            let session = self.models.session.clone();
            session.update(cx, |session, cx| match (cut, incoming.plan) {
                (Some((cut, module, seconds)), _) => {
                    put_on_cut(session, (&cut, module), seconds, window, cx);
                }
                (None, Some(plan)) => session.edit(plan, window, cx),
                (None, None) => {}
            });
        }
        go_home(window, cx);
        cx.notify();
    }

    /// The cut that couldn't take a transition, with the transition.
    fn refused_cut(
        &self,
        incoming: &Incoming,
        cx: &App,
    ) -> Option<(Id, &'static str, Option<f64>)> {
        let What::Effect(Applied::Transition(module), seconds) = incoming.carried else {
            return None;
        };
        incoming.plan.as_ref().filter(|plan| plan.is_err())?;
        let frame = self.scale(cx).frame(self.local(incoming.pointer, cx).0);
        let cut = cut_near(&*self.board(cx)?, frame).ok()?;
        Some((cut, module, seconds))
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
        let plan = self.incoming.take().and_then(|incoming| incoming.plan);
        if let Some(Err(reason)) = &plan {
            let news = format!("{reason} The files go to the media.");
            Popups::toast(Toast::new(news), window, cx);
        }
        let snapped = plan.and_then(|plan| plan.ok()?.snapped);
        let frame = snapped.unwrap_or_else(|| self.scale(cx).frame(at.0).round());
        let is_inside = self.models.session.read(cx).is_inside();
        let link = link_of(paths);
        let mut paths = names_of(paths);
        if is_inside {
            self.place_known(&mut paths, (frame, at.1), window, cx);
            if paths.is_empty() {
                return;
            }
            Popups::toast(Toast::new(TO_THE_MEDIA), window, cx);
        }
        let track = self.board(cx).and_then(|board| {
            let drop = drop_at(&self.rows(&board, cx), at.1);
            media_lane(&board, drop).map(str::to_string)
        });
        let leaves_overlays = (!self.models.stage.read(cx).linking).then_some(true);
        let place = (!is_inside).then_some(DropPlace {
            frame,
            track,
            leaves_overlays,
        });
        self.models
            .session
            .update(cx, |session, cx| session.preview(None, cx));
        if let Some(link) = link {
            import_this_link(&self.models, &link, place, window, cx);
        } else {
            let import = Import { paths, drop: place };
            import_from_this_mac(&self.models, import, window, cx);
        }
        cx.notify();
    }

    /// Places those of the files that are in the project already, and takes them out of `paths`.
    fn place_known(
        &self,
        paths: &mut Vec<String>,
        (frame, down): (f64, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.models.session.clone();
        let (Some(board), Some(open)) = (self.board(cx), session.read(cx).open()) else {
            return;
        };
        if away::of(window, cx).is_some() {
            return;
        }
        let folder = PathBuf::from(&open.snapshot.dir);
        let real = |path: &Path| path.canonicalize().ok();
        let known: HashMap<_, _> = board
            .project
            .media
            .iter()
            .filter_map(|media| Some((real(&folder.join(&media.path))?, media)))
            .collect();
        let mut found = Vec::new();
        paths.retain(|path| {
            let media = real(Path::new(path)).and_then(|path| known.get(&path));
            found.extend(media.map(|media| &***media));
            media.is_none()
        });
        if !found.is_empty() {
            let drop = drop_at(&self.rows(&board, cx), down);
            let plan = drop_several(&board, &found, new_lengths(cx).still, frame, drop);
            session.update(cx, |session, cx| session.edit(plan, window, cx));
        }
    }
}

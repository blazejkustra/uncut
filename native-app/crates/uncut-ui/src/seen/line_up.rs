//! Lining recordings up by their sound: how far it is, what came of it, and which sound to keep.

use std::rc::Rc;

use gpui::{Context, Entity, Window};
use uncut_model::Id;
use uncut_protocol::{LineUpBySound, Refusal, SoundLineUp, VisionEdited, call};

use super::SeenThings;
use crate::parts::{Popups, Run, Toast};
use crate::session::{OF_EDIT, Session};
use crate::timeline::plan::use_sound_of;

const LISTENING: &str = "lining up by sound";

impl SeenThings {
    /// `sound`: the recording that is heard from then on.
    pub fn line_up(
        &mut self,
        items: Vec<Id>,
        sound: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = items.first().cloned().filter(|_| self.lining_up.is_none()) else {
            return;
        };
        let asked = LineUpBySound {
            item_ids: items.clone(),
            sound_id: sound,
        };
        let answer = call::<SoundLineUp>(&self.client, asked);
        self.waiting.insert(first.clone());
        self.lining_up = Some(items);
        cx.notify();
        let this = cx.entity();
        let cancel: Run = Rc::new(move |_, cx| {
            this.update(cx, |seen, cx| seen.cancel(&first, cx));
        });
        let toast = Toast::new("Listening to the recordings…")
            .stays()
            .about(LISTENING)
            .action("Cancel", cancel);
        window.defer(cx, |window, cx| {
            Popups::toast(toast, window, cx);
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| this.lined_up(answer, window, cx))
                .ok();
        })
        .detach();
    }

    /// The first of the selected items, while they are listened to.
    pub(super) fn listened_to(&self) -> Option<&Id> {
        self.lining_up.as_ref()?.first()
    }

    pub(super) fn tell_how_far(&self, window: &mut Window, cx: &mut Context<Self>) {
        let told = self.listened_to().and_then(|first| self.asked(first));
        if let Some(told) = told {
            window.defer(cx, move |window, cx| {
                Popups::retell(LISTENING, told.text, window, cx);
            });
        }
    }

    fn lined_up(
        &mut self,
        answer: Result<VisionEdited, Refusal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(items) = self.lining_up.take() else {
            return;
        };
        self.waiting.remove(&items[0]);
        cx.notify();
        let toast = match answer {
            Ok(edited) => edited.note.map(|note| {
                let toast = Toast::new(note).about(OF_EDIT);
                match edited.best_sound.zip(self.session.upgrade()) {
                    Some((best, session)) => {
                        let name = format!("Use the sound of {}", best.name);
                        let run = use_sound(&session, &cx.entity(), items, best.item_id);
                        toast.action(name, run)
                    }
                    None => toast,
                }
            }),
            Err(refusal) => Some(Toast::error(refusal.message)),
        };
        window.defer(cx, |window, cx| {
            Popups::close_about(LISTENING, window, cx);
            if let Some(toast) = toast {
                Popups::toast(toast, window, cx);
            }
        });
    }
}

/// Only this one of the recordings is heard from then on. They are listened to first when it can't
/// be told from the timeline which part of it belongs where.
pub fn use_sound(
    session: &Entity<Session>,
    seen: &Entity<SeenThings>,
    items: Vec<Id>,
    sound: Id,
) -> Run {
    let (session, seen) = (session.clone(), seen.clone());
    Rc::new(move |window, cx| {
        let Some(board) = session.read(cx).kept_board() else {
            return;
        };
        if board.desk().is_out_of_line(&items, &sound) {
            let (items, sound) = (items.clone(), sound.clone());
            seen.update(cx, |seen, cx| seen.line_up(items, Some(sound), window, cx));
            return;
        }
        session.update(cx, |session, cx| {
            session.edit(use_sound_of(&board, &items, &sound), window, cx);
        });
    })
}

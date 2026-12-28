//! Lining recordings up by their sound: how far it is, what came of it, and which sound to keep.

use std::rc::Rc;

use gpui::{Context, Entity, SharedString, Window};
use uncut_model::Id;
use uncut_protocol::{LineUpBySound, Refusal, SoundLineUp, VisionEdited, call};

use super::SeenThings;
use crate::parts::{Popups, Run, Toast};
use crate::session::{OF_EDIT, Session};
use crate::timeline::plan::Plan;

const LISTENING: &str = "lining up by sound";

impl SeenThings {
    pub fn line_up(&mut self, items: Vec<Id>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(first) = items.first().cloned().filter(|_| self.lining_up.is_none()) else {
            return;
        };
        let asked = LineUpBySound {
            item_ids: items.clone(),
            sound_id: None,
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

    /// Whether these are what was lined up last.
    pub fn is_in_line(&self, items: &[Id]) -> bool {
        self.in_line.len() == items.len() && items.iter().all(|id| self.in_line.contains(id))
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
                self.in_line.clone_from(&items);
                let toast = Toast::new(note).about(OF_EDIT);
                match self.best_sound(&items, cx) {
                    Some((name, run)) => toast.action(name, run),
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

    /// Offers the sound that somebody most likely recorded for its quality.
    fn best_sound(&self, items: &[Id], cx: &Context<Self>) -> Option<(SharedString, Run)> {
        let session = self.session.upgrade()?;
        let board = session.read(cx).kept_board()?;
        let sounds = board.desk().sounds_to_use(items);
        let best = sounds.into_iter().next().filter(|sound| !sound.is_used)?;
        let name = format!("Use the sound of {}", best.name);
        Some((name.into(), use_sound(&session, items.to_vec(), best.item)))
    }
}

/// Only this one of the recordings is heard from then on.
pub fn use_sound(session: &Entity<Session>, items: Vec<Id>, sound: Id) -> Run {
    let session = session.clone();
    Rc::new(move |window, cx| {
        session.update(cx, |session, cx| {
            if let Some(board) = session.kept_board() {
                let plan = board.desk().use_sound_of(&items, &sound);
                session.edit(plan.map(Plan::from), window, cx);
            }
        });
    })
}

//! Edits made by words. The sound is measured first, so that a cut lies where it is quiet.

use std::sync::Arc;

use gpui::{Context, Window};
use uncut_core::captions::{CAPTION_STYLES, RemadePieces};
use uncut_core::plan::Desk;
use uncut_core::text::name_shipped_fonts;
use uncut_core::transcript::{CaptionsAsked, Transcribed, TranscriptCut};
use uncut_model::Id;

use super::Words;
use crate::analyses::Analyses;
use crate::preferences::preferences;
use crate::timeline::plan::{Plan, Planned};

/// What goes from the whole edit at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sweep {
    Fillers,
    Pauses,
}

fn planned(cut: Result<TranscriptCut, String>) -> Planned {
    let cut = cut?;
    match cut.plan.is_empty() {
        true => {
            let why = cut.notes.into_iter().next();
            Err(why.unwrap_or_else(|| "There is nothing to cut here.".to_string()))
        }
        false => Ok(Plan::from(cut.plan)),
    }
}

impl Words {
    /// Why nothing can be cut by words now.
    pub fn obstacle(&self, cx: &gpui::App) -> Option<&'static str> {
        let board = self.session.read(cx).kept_board()?;
        let is_locked = || {
            let main = board.project.main_track();
            self.scope.is_none() && main.is_some_and(|main| main.locked == Some(true))
        };
        match () {
            () if self.is_measuring => Some("The sound is being measured"),
            () if is_locked() => Some("The main track is locked"),
            () => None,
        }
    }

    pub fn has_picked(&self) -> bool {
        !self.picked().is_empty()
    }

    pub fn cut_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = self.page.heard_words(self.picked());
        let mut media: Vec<Id> = picked.iter().map(|word| word.media.to_string()).collect();
        media.sort();
        media.dedup();
        self.edit(
            media,
            |this, desk, transcribed, _| {
                let picked = this.page.heard_words(this.picked());
                planned(desk.cut_words(transcribed, &picked, this.scope.as_ref()))
            },
            window,
            cx,
        );
    }

    pub fn sweep(&mut self, what: Sweep, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.session.read(cx).kept_board() else {
            return;
        };
        if self.is_transcribing(cx) {
            return;
        }
        let media = self.media(board.desk());
        self.edit(
            media,
            move |this, desk, transcribed, _| {
                let scope = this.scope.as_ref();
                planned(match what {
                    Sweep::Fillers => desk.remove_fillers(transcribed, scope),
                    Sweep::Pauses => desk.remove_pauses(transcribed, this.least_pause, scope),
                })
            },
            window,
            cx,
        );
    }

    /// Makes captions from every word that is read, or makes them again, and selects them.
    pub fn make_captions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.session.read(cx).kept_board() else {
            return;
        };
        let media = self.media(board.desk());
        self.edit(
            media,
            |this, desk, transcribed, cx| {
                let style = preferences(cx).caption_style.clone();
                let is_known = |id: &String| CAPTION_STYLES.iter().any(|style| style.id == id);
                let asked = CaptionsAsked {
                    mode: this.captions.mode,
                    look: this.captions.look.clone(),
                    style: style.filter(is_known),
                };
                let mut made = desk.make_all_captions(transcribed, &asked, this.scope.as_ref())?;
                name_shipped_fonts(desk.project(), &mut made.plan.ops);
                Ok(Plan {
                    select: vec![made.item],
                    ..Plan::from(made.plan)
                })
            },
            window,
            cx,
        );
    }

    /// What becomes of the pieces of the captions when they are made again.
    pub fn pieces_to_remake(&self, cx: &gpui::App) -> RemadePieces {
        let board = self.session.read(cx).kept_board();
        let transcribed = self.analyses.read(cx).transcribed();
        let pieces = board.map(|board| {
            let scope = self.scope.as_ref();
            board.desk().pieces_to_remake(transcribed, scope)
        });
        pieces.unwrap_or_default()
    }

    /// Plans on the project as it is once the sound has been measured.
    fn edit(
        &mut self,
        media: Vec<Id>,
        plan: impl FnOnce(&Self, &Desk, &Transcribed, &gpui::App) -> Planned + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.obstacle(cx).is_some() {
            return;
        }
        let open = self.analyses.read(cx).to_measure(&media);
        self.is_measuring = !open.is_empty();
        cx.notify();
        let measured = Analyses::measure(self.analyses.downgrade(), open, &cx.to_async());
        cx.spawn_in(window, async move |this, cx| {
            measured.await;
            this.update_in(cx, |this, window, cx| {
                this.is_measuring = false;
                this.refresh(cx);
                cx.notify();
                let Some(board) = this.session.read(cx).kept_board() else {
                    return;
                };
                let transcribed = Arc::clone(this.analyses.read(cx).transcribed());
                let planned = plan(this, board.desk(), &transcribed, cx);
                if planned.is_ok() {
                    this.picked = None;
                }
                this.session
                    .update(cx, |session, cx| session.edit(planned, window, cx));
            })
            .ok();
        })
        .detach();
    }
}

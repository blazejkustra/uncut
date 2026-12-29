//! What agents changed on the timeline, outlined for a moment.

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    BorderStyle, Bounds, Context, IntoElement, Pixels, Render, Rgba, Styled as _, Window, canvas,
    outline, px,
};
use uncut_model::Id;

use super::board::Board;
use super::lay::Lay;
use crate::desk::Models;
use crate::theme;

const SHOWS_FOR: Duration = Duration::from_secs(1);
const MOST_UNMATCHED: usize = 8;

struct Change {
    ids: Vec<Id>,
    agent: usize,
}

struct Seen {
    dir: String,
    revision: u64,
    board: Arc<Board>,
}

pub struct Changes {
    models: Models,
    changes: Vec<Change>,
    /// What revisions changed that no agent has claimed yet.
    unmatched: Vec<(u64, Vec<Id>)>,
    seen: Option<Seen>,
}

impl Changes {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.talk, |this, _, cx| this.show_changes(cx))
            .detach();
        cx.observe(&models.session, |this, _, cx| {
            this.note_changes(cx);
            this.show_changes(cx);
            this.redraw(cx);
        })
        .detach();
        cx.observe(&models.stage, |this, _, cx| this.redraw(cx))
            .detach();
        Self {
            models,
            changes: Vec::new(),
            unmatched: Vec::new(),
            seen: None,
        }
    }

    fn redraw(&self, cx: &mut Context<Self>) {
        if !self.changes.is_empty() {
            cx.notify();
        }
    }

    fn note_changes(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.models.session.read(cx).open() else {
            self.seen = None;
            return;
        };
        let now = Seen {
            dir: open.snapshot.dir.clone(),
            revision: open.snapshot.revision,
            board: open.board().clone(),
        };
        let before = self.seen.replace(now);
        let now = self.seen.as_ref().filter(|now| {
            let before = before.as_ref();
            before.is_some_and(|it| it.dir == now.dir && it.revision != now.revision)
        });
        let Some((now, before)) = now.zip(before.as_ref()) else {
            return;
        };
        let ids = changed(&before.board, &now.board);
        self.unmatched.push((now.revision, ids));
        let too_many = self.unmatched.len().saturating_sub(MOST_UNMATCHED);
        self.unmatched.drain(..too_many);
    }

    fn show_changes(&mut self, cx: &mut Context<Self>) {
        let state = self.models.talk.read(cx).state().clone();
        let count = self.changes.len();
        for (place, agent) in state.agents.iter().enumerate() {
            let is_its =
                |(revision, _): &mut (u64, Vec<Id>)| agent.hand.revisions.contains(revision);
            let its = self.unmatched.extract_if(.., is_its);
            self.changes
                .extend(its.map(|(_, ids)| Change { ids, agent: place }));
        }
        let added = self.changes.len() - count;
        if added == 0 {
            return;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWS_FOR).await;
            this.update(cx, |this, cx| {
                this.changes.drain(..added);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn outlines(&self, lay: &Lay) -> Vec<(Bounds<Pixels>, Rgba)> {
        let changes = self.changes.iter();
        let boxes = changes.flat_map(|change| {
            let ink = theme::agent(change.agent);
            let ids = change.ids.iter();
            ids.filter_map(move |id| Some((lay.bounds_of(id)?, ink)))
        });
        boxes.collect()
    }
}

impl Render for Changes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lay = Lay::now(&self.models, cx);
        let boxes = lay.map(|lay| self.outlines(&lay)).unwrap_or_default();
        canvas(
            |_, _, _| (),
            move |area, (), window, _| {
                window.with_content_mask(Some(gpui::ContentMask { bounds: area }), |window| {
                    for (bounds, ink) in &boxes {
                        let ring = outline(*bounds + area.origin, *ink, BorderStyle::Solid);
                        window.paint_quad(ring.border_widths(px(2.0)).corner_radii(px(4.0)));
                    }
                });
            },
        )
        .size_full()
    }
}

/// Items that are new, or have other settings than before.
fn changed(before: &Board, now: &Board) -> Vec<Id> {
    let is_other = |id: &str| {
        let pair = before.clip(id).zip(now.clip(id));
        pair.is_none_or(|(old, new)| !Arc::ptr_eq(&old.item, &new.item) && old.item != new.item)
    };
    let all = now.clips().map(|(_, clip)| clip.id());
    all.filter(|id| is_other(id)).map(str::to_string).collect()
}

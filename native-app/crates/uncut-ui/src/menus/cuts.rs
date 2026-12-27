//! The menu of a cut of the main track: its transition, how long it is, and taking it away.

use gpui::App;
use uncut_core::plan::{TRANSITIONS, seconds_label, transition_name};
use uncut_model::Id;

use super::{On, Rows};
use crate::desk::Models;
use crate::parts::{Entry, Item};
use crate::preferences::{TRANSITION_SECONDS, preferences};
use crate::timeline::cuts::put_on_cut;
use crate::timeline::plan::set_transition;

pub fn cut_menu(id: &Id, models: &Models, cx: &App) -> Vec<Entry> {
    let Some(mut rows) = Rows::new(On::here(models, cx), models, cx) else {
        return Vec::new();
    };
    let board = rows.board.clone();
    let now = board
        .clip(id)
        .and_then(|clip| clip.item.transition_in.clone());
    let usual = preferences(cx).transition_seconds;
    let kinds = rows.rows_beside(|rows| {
        for info in &TRANSITIONS {
            let is_now = now.as_ref().is_some_and(|now| now.module == info.module);
            let id = id.clone();
            let session = models.session.clone();
            let put = Item::new(info.name, move |window, cx| {
                session.update(cx, |session, cx| {
                    put_on_cut(session, (&id, info.module), usual, window, cx);
                });
            });
            rows.entries.push(put.checked(is_now).into());
        }
    });
    let name = match &now {
        Some(now) => format!("Transition, {}", transition_name(&now.module)),
        None => "Add a transition".to_string(),
    };
    rows.entries.push(Item::more(name, kinds).into());
    let Some(now) = now else {
        return rows.done();
    };
    let lengths = rows.rows_beside(|rows| {
        for seconds in TRANSITION_SECONDS {
            let frames = (seconds * board.fps).round();
            let (id, module) = (id.clone(), now.module.clone());
            let is_now = frames == now.duration;
            rows.choice(
                seconds_label(frames, board.fps),
                Some(is_now),
                move |board| set_transition(board, &id, Some((&module, frames))),
            );
        }
    });
    let id = id.clone();
    rows.entries.push(Item::more("Length", lengths).into());
    rows.line()
        .choice("Remove the transition", None, move |board| {
            set_transition(board, &id, None)
        });
    rows.done()
}

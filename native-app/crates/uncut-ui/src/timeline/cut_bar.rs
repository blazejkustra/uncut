//! What the edit bar shows for a chosen cut: its transition and how long that is.

use gpui::{AnyElement, App, IntoElement as _, SharedString};
use uncut_core::plan::TRANSITIONS;
use uncut_model::Id;

use super::board::Board;
use super::cuts::put_transition;
use super::plan::set_transition;
use crate::desk::Models;
use crate::parts::Select;
use crate::preferences::preferences;
use crate::values::{Value, value_field};

pub fn cut_values(models: &Models, board: &Board, cut: &Id, cx: &App) -> Vec<AnyElement> {
    let Some(clip) = board.clip(cut) else {
        return Vec::new();
    };
    let now = clip.item.transition_in.as_ref();
    let place = now.map_or(Some(0), |now| {
        let mut all = TRANSITIONS.iter();
        all.position(|info| info.module == now.module)
            .map(|at| at + 1)
    });
    let names = TRANSITIONS.iter().map(|info| SharedString::from(info.name));
    let names = std::iter::once(SharedString::from("No transition")).chain(names);
    let (session, id) = (models.session.clone(), cut.clone());
    let choice = Select::new(
        "cut-transition",
        "Transition",
        names,
        place,
        move |index, window, cx| {
            let usual = preferences(cx).transition_seconds;
            session.update(cx, |session, cx| {
                let Some(board) = session.kept_board() else {
                    return;
                };
                let plan = match index.checked_sub(1) {
                    Some(at) => put_transition(&board, &id, TRANSITIONS[at].module, usual),
                    None => set_transition(&board, &id, None),
                };
                session.edit(plan, window, cx);
            });
        },
    );
    let mut shown = vec![choice.into_any_element()];
    if now.is_some() {
        let ids = [cut.clone()];
        let length = value_field(models, board, &ids, Value::TransitionLength, cx);
        shown.push(length.into_any_element());
    }
    shown
}

//! The control whose value is being dragged, so that Esc can give the drag up wherever the
//! keyboard is.

use std::rc::Rc;

use gpui::{App, Global, Window};

use super::Run;

#[derive(Default)]
struct Hold(Option<Run>);

impl Global for Hold {}

pub fn hold(give_up: impl Fn(&mut Window, &mut App) + 'static, cx: &mut App) {
    cx.set_global(Hold(Some(Rc::new(give_up))));
}

pub fn release_hold(cx: &mut App) {
    cx.set_global(Hold(None));
}

/// True if something was held.
pub fn give_up_hold(window: &mut Window, cx: &mut App) -> bool {
    let held = cx.default_global::<Hold>().0.take();
    let was_held = held.is_some();
    if let Some(give_up) = held {
        give_up(window, cx);
    }
    was_held
}

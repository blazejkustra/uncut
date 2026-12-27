//! How loud a microphone is, on a scale of decibels.

use gpui::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, px, relative,
};

use crate::theme;

const QUIETEST: f32 = -60.0;
const LOUD: f32 = -12.0;
const TOO_LOUD: f32 = -3.0;

fn decibels(level: f32) -> f32 {
    20.0 * level.max(1e-6).log10()
}

fn along(db: f32) -> f32 {
    (1.0 - db / QUIETEST).clamp(0.0, 1.0)
}

/// Green up to -12 dB, amber up to -3 and red above, with a mark at the loudest.
pub fn meter(id: &'static str, level: f32, peak: f32) -> AnyElement {
    let (now, top) = (decibels(level), decibels(peak));
    let colour = match now {
        it if it > TOO_LOUD => theme::ERROR,
        it if it > LOUD => theme::WARNING,
        _ => theme::OK,
    };
    let mark = (top > QUIETEST).then(|| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(along(top) * 0.99))
            .w(px(2.0))
            .bg(theme::TEXT_2)
    });
    let says = match now > QUIETEST {
        true => format!("{} dB", now.round()),
        false => "Silent".to_string(),
    };
    div()
        .id(id)
        .role(Role::Meter)
        .aria_label(format!("Level of the microphone, {says}"))
        .relative()
        .h(px(6.0))
        .my(px(4.0))
        .rounded(px(3.0))
        .overflow_hidden()
        .bg(theme::RAISED)
        .child(div().h_full().w(relative(along(now))).bg(colour))
        .children(mark)
        .into_any_element()
}

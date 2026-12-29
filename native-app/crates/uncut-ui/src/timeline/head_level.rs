//! The volume of a sound track in its head.

use gpui::{IntoElement, ParentElement as _, SharedString, Styled as _, div, px};

use super::board::{Board, Lane, LaneKind};
use super::plan::{Switch, set_track_volume};
use crate::desk::Models;
use crate::number;
use crate::parts::{Look as _, Slider, words};
use crate::theme;
use crate::values::change;

const ENDS: (f64, f64) = (-60.0, 12.0);
/// A head this tall has room for the volume under the name.
const ROOM: f32 = 52.0;
pub const NAME_ROW: f32 = 32.0;

pub fn has_level(lane: &Lane, height: f32) -> bool {
    lane.kind == LaneKind::Sound && height >= ROOM
}

pub fn level(models: &Models, lane: &Lane) -> impl IntoElement + use<> {
    let track = &lane.track;
    let mixer = track.mixer.as_ref();
    let db = mixer.and_then(|mixer| mixer.gain_db).unwrap_or(0.0);
    let shown: SharedString = number::decibels(db).into();
    let (models, id) = (models.clone(), track.id.clone());
    let slider = Slider::new(
        SharedString::from(format!("{id}-volume")),
        format!("Volume of {}", track.name),
        ENDS,
        db,
        move |to, window, cx| {
            let planned = |board: &Board, now: f64, _: f64| set_track_volume(board, &id, now);
            change(&models, to, planned, window, cx);
        },
    )
    .step(0.5)
    .default_value(0.0)
    .shown(shown.clone());
    let is_silent = Switch::Mute.is_on(track);
    div()
        .absolute()
        .left(px(12.0))
        .right(px(8.0))
        .top(px(NAME_ROW - 4.0))
        .h(px(24.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .opacity(if is_silent { 0.5 } else { 1.0 })
        .child(slider)
        .child(
            words(shown, theme::TINY, theme::TEXT_3)
                .w(px(44.0))
                .flex_none()
                .text_right()
                .figures(),
        )
}

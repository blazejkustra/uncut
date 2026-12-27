//! One effect: a click puts it on what is chosen, a drag where it is let go.

use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, RenderImage, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window, div, img, px,
};
use uncut_model::Id;

use super::samples::chosen_clips;
use super::{EffectLibrary, GAP, SIDE};
use crate::assets::Icon;
use crate::desk::Models;
use crate::parts::{Look as _, Tip, icon, leave_after_click, ring, words};
use crate::preferences::preferences;
use crate::theme;
use crate::timeline::applied::Applied;
use crate::timeline::board::{Board, Clip};
use crate::timeline::cuts::{Fit, cut_near, fit_of, put_on_cut};
use crate::timeline::incoming::{Carried, EffectDrag};
use crate::timeline::plan::Planned;

const LEAST: f32 = 88.0;
/// How much of its picture shows where a transition doesn't fit.
const UNFIT: f32 = 0.35;
const NO_CLIP: &str = "Select a clip, or put the playhead on one.";

/// Puts it on the chosen cut or clips, else on what is nearest to the playhead.
fn apply(applied: &Applied, models: &Models, window: &mut Window, cx: &mut App) {
    let playhead = models.transport.read(cx).frame();
    let seconds = preferences(cx).transition_seconds;
    models.session.update(cx, |session, cx| {
        let Some(board) = session.kept_board() else {
            return;
        };
        let Applied::Transition(module) = applied else {
            let plan = on_clips(applied, &board, &session.selected, playhead);
            return session.edit(plan, window, cx);
        };
        let chosen = session.cut.clone();
        match chosen.map_or_else(|| cut_near(&board, module, playhead), Ok) {
            Ok(cut) => put_on_cut(session, (&cut, module), seconds, window, cx),
            Err(problem) => session.edit(Err(problem), window, cx),
        }
    });
}

fn on_clips(applied: &Applied, board: &Board, selected: &[Id], playhead: f64) -> Planned {
    let clips = chosen_clips(board, selected, playhead).into_iter();
    let ids: Vec<Id> = clips.map(|clip| clip.item.id.clone()).collect();
    match ids.is_empty() {
        true => Err(NO_CLIP.to_string()),
        false => applied.switch(board, &ids),
    }
}

/// What a transition does on the chosen cut.
fn fit_on(applied: &Applied, cut: Option<&str>, board: &Board, cx: &App) -> Option<Fit> {
    let Applied::Transition(module) = applied else {
        return None;
    };
    let seconds = preferences(cx).transition_seconds;
    Some(fit_of(board, cut?, module, seconds))
}

impl EffectLibrary {
    pub(super) fn sheet(
        &self,
        name: &'static str,
        tiles: &[(usize, Applied)],
        (board, target): (&Board, &[&Clip]),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let room = (self.width - 2.0 * SIDE).max(LEAST);
        let columns = ((room + GAP) / (LEAST + GAP)).floor().max(1.0);
        let width = ((room - GAP * (columns - 1.0)) / columns).floor();
        let cut = target.first().map(|clip| clip.id());
        let tiles: Vec<_> = tiles
            .iter()
            .map(|(place, applied)| {
                let mut target = target.iter();
                let is_on = target.len() > 0 && target.all(|clip| applied.is_on(&clip.item));
                let fit = fit_on(applied, cut, board, cx);
                self.tile(*place, applied, is_on, fit, width, cx)
            })
            .collect();
        div()
            .id(SharedString::from(format!("{name} tiles")))
            .role(Role::Group)
            .aria_label(name)
            .flex()
            .flex_wrap()
            .gap_x(px(GAP))
            .gap_y(px(GAP + 2.0))
            .children(tiles)
            .into_any_element()
    }

    fn tile(
        &self,
        place: usize,
        applied: &Applied,
        is_on: bool,
        fit: Option<Fit>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let playing = self.playing.as_ref().filter(|it| it.tile == place);
        let step = playing.map_or(0, |playing| playing.step);
        let picture = self
            .samples
            .update(cx, |samples, cx| samples.of(place, step, applied, cx));
        let carried = EffectDrag {
            applied: applied.clone(),
            picture: picture.clone(),
        };
        let name = SharedString::from(applied.name().to_string());
        let applied = applied.clone();
        let models = self.models.clone();
        let (length, problem) = match fit {
            Some(Fit::Goes(length)) => (Some(length), None),
            Some(Fit::Not { short, problem }) => (Some(short), Some(SharedString::from(problem))),
            None => (None, None),
        };
        let fits = problem.is_none();
        let length = length.map(|length| {
            words(length, theme::TINY, theme::TEXT_3)
                .figures()
                .whitespace_normal()
        });
        div()
            .id(("effect", place))
            .role(Role::Button)
            .aria_label(name.clone())
            .aria_selected(is_on)
            .tab_index(0)
            .cursor_pointer()
            .when_some(problem, |it, problem| {
                it.aria_description(format!("Doesn't fit here. {problem}"))
                    .tooltip(Tip::view(name.clone(), "".into(), Some(problem)))
            })
            .focus_visible(ring)
            .rounded(theme::RADIUS_CLIP)
            .w(px(width))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| match *over {
                true => this.play(place, cx),
                false => this.stop(place, cx),
            }))
            .on_click(move |_, window, cx| {
                leave_after_click(window, cx);
                apply(&applied, &models, window, cx);
            })
            .on_drag(carried, |drag, grip, _, cx| {
                cx.new(|_| Carried::effect(drag, grip))
            })
            .child(
                frame(picture, is_on)
                    .h(px((width * 9.0 / 16.0).round()))
                    .when(!fits, |it| it.opacity(UNFIT)),
            )
            .child(
                words(name, theme::SMALL, theme::TEXT_2)
                    .when(is_on, |it| it.text_color(theme::TEXT))
                    .when(!fits, |it| it.text_color(theme::DISABLED))
                    .truncate()
                    .pt(px(4.0)),
            )
            .children(length)
            .into_any_element()
    }
}

fn frame(picture: Option<Arc<RenderImage>>, is_on: bool) -> gpui::Div {
    let picture = match picture {
        Some(picture) => img(picture)
            .size_full()
            .rounded(theme::RADIUS_CLIP)
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => icon(Icon::Effects, 18.0, theme::DISABLED).into_any_element(),
    };
    let ring = is_on.then(|| {
        div()
            .absolute()
            .inset_0()
            .rounded(theme::RADIUS_CLIP)
            .border_2()
            .border_color(theme::ACCENT)
    });
    div()
        .relative()
        .w_full()
        .rounded(theme::RADIUS_CLIP)
        .overflow_hidden()
        .bg(theme::RAISED)
        .flex()
        .items_center()
        .justify_center()
        .child(picture)
        .children(ring)
}

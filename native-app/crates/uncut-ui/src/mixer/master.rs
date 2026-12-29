use gpui::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_model::Project;

use super::strip::{column, opening, scale, strip_of, volume_field};
use super::{Source, Strips};
use crate::desk::Models;
use crate::loudness::play_at_target;
use crate::number::{lufs, with_unit};
use crate::parts::{
    Button, Change, Fader, Look as _, NumberField, Popups, Select, Slider, Switch, Tip, words,
};
use crate::preferences::preferences;
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{
    DEFAULT_CEILING, TARGETS, ceiling_of, set_ceiling, set_master_volume, set_target, target_of,
};
use crate::values::{Keep, apply, change};

const WIDTH: f32 = 236.0;
const PANEL: f32 = 280.0;
/// Two bars of the level and one of the limiter.
const METER: f32 = 20.0;

fn slides(models: &Models) -> impl Fn(Change, &mut Window, &mut gpui::App) + 'static {
    let models = models.clone();
    move |to, window, cx| {
        let planned = |board: &Board, now: f64, _: f64| Ok(set_master_volume(&board.project, now));
        change(&models, to, planned, window, cx);
    }
}

impl Strips {
    pub(super) fn master(&self, board: &Board, cx: &App) -> impl IntoElement + use<> {
        let project = &board.project;
        let db = project.master.as_ref().and_then(|it| it.gain_db);
        let db = db.unwrap_or(0.0);
        let fader = div()
            .flex()
            .flex_none()
            .h_full()
            .child(scale())
            .child(Fader::new(
                "master fader",
                "Master volume",
                db,
                slides(&self.models),
            ))
            .child(div().w(px(4.0)))
            .child(self.meter(Source::Master, METER));
        let title = words("Master", theme::BODY, theme::TEXT)
            .font_weight(theme::MEDIUM)
            .h(px(20.0));
        let volume = volume_field(
            "master volume".into(),
            "Master volume".into(),
            db,
            slides(&self.models),
        );
        column(
            "master",
            "Master".into(),
            title,
            self.finish(project, cx).into_any_element(),
            fader.into_any_element(),
            div().flex().justify_end().child(volume).into_any_element(),
        )
        .w(px(WIDTH))
        .border_l_1()
        .border_color(theme::HAIRLINE)
    }

    fn preview(&self, cx: &App) -> Select {
        let is_at_target = preferences(cx).plays_at_target;
        Select::new(
            "preview-loudness",
            "How loud the preview plays",
            ["At target", "As mixed"],
            Some(usize::from(!is_at_target)),
            |index, _, cx| play_at_target(index == 0, cx),
        )
    }

    /// How loud the mix is, and what the target does to it.
    fn loudness(&self, cx: &App) -> impl IntoElement + use<> {
        let loudness = self.models.loudness.read(cx);
        let (short, whole) = loudness.in_words(cx);
        let has_failed = loudness.problem().is_some() && preferences(cx).plays_at_target;
        let colour = match has_failed {
            true => theme::WARNING,
            false => theme::TEXT_3,
        };
        let model = self.models.loudness.clone();
        let again = has_failed.then(|| {
            Button::quiet("measure-again", "Try again")
                .size(theme::SMALL)
                .height(theme::DENSE)
                .padding(6.0)
                .on_press(move |_, _, cx| model.update(cx, |it, cx| it.measure_again(cx)))
        });
        div()
            .child(
                words(short, theme::SMALL, colour)
                    .id("mix-loudness")
                    .role(Role::Status)
                    .aria_label(whole.clone())
                    .tooltip(Tip::view(whole.into(), SharedString::default(), None))
                    .tooltip_show_delay(theme::TOOLTIP_AFTER)
                    .figures()
                    .whitespace_normal(),
            )
            .children(again.map(|again| div().ml(px(-6.0)).child(again)))
    }

    fn own_target(&self, target: f64) -> impl IntoElement + use<> {
        let models = self.models.clone();
        let sends = move |to: Change, window: &mut Window, cx: &mut App| {
            let planned = |board: &Board, now: f64, _: f64| Ok(set_target(&board.project, now));
            change(&models, to, planned, window, cx);
        };
        NumberField::new(
            "target-lufs",
            "Target loudness",
            target,
            lufs(target),
            sends,
        )
        .without_label()
        .step(1.0)
        .range(-30.0, -5.0)
        .default_value(-14.0)
        .width(88.0)
    }

    /// What the whole mix goes through last.
    fn finish(&self, project: &Project, cx: &App) -> impl IntoElement + use<> {
        let ceiling = ceiling_of(project);
        let state = match ceiling {
            Some(ceiling) => format!("Limiter, {}", with_unit(ceiling, 0.1, "dB")),
            None => "Limiter, off".to_string(),
        };
        let models = self.models.clone();
        let limiter = opening(
            "limiter",
            "Limiter",
            state,
            ceiling.is_none(),
            move |press, window, cx| {
                let panel = cx.new(|cx| LimiterPanel::new(models.clone(), cx));
                Popups::panel_beside(strip_of(press, WIDTH), PANEL, panel.into(), window, cx);
            },
        );
        let target = target_of(project);
        let chosen = TARGETS.iter().position(|(lufs, _)| *lufs == target);
        let names = TARGETS.map(|(value, name)| format!("{name}, {}", lufs(value)));
        let models = self.models.clone();
        let select = Select::new("target", "Loudness target", names, chosen, {
            move |index, window, cx| {
                let planned =
                    |board: &Board, _: f64| Ok(set_target(&board.project, TARGETS[index].0));
                apply(&models, Keep::Edit, planned, window, cx);
            }
        });
        let shown = match chosen {
            Some(index) => TARGETS[index].1.to_string(),
            None => lufs(target),
        };
        div()
            .id("finish")
            .overflow_y_scroll()
            .ml(px(-6.0))
            .pl(px(6.0))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .child(limiter)
            .child(titled("Target", select.shown(shown)))
            .child(self.own_target(target))
            .child(titled("Preview", self.preview(cx)))
            .child(self.loudness(cx))
    }
}

fn titled(title: &'static str, choice: Select) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(words(title, theme::SMALL, theme::TEXT_3))
        .child(choice)
}

struct LimiterPanel {
    models: Models,
}

impl LimiterPanel {
    fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        Self { models }
    }

    fn sends(&self) -> impl Fn(Change, &mut Window, &mut gpui::App) + 'static {
        let models = self.models.clone();
        move |to, window, cx| {
            let planned =
                |board: &Board, now: f64, _: f64| Ok(set_ceiling(&board.project, Some(now)));
            change(&models, to, planned, window, cx);
        }
    }
}

impl Render for LimiterPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let board = self.models.session.read(cx).board();
        let ceiling = board.and_then(|board| ceiling_of(&board.project));
        let models = self.models.clone();
        let switch = Switch::new("limiter-on", "Limiter", ceiling.is_some(), {
            move |on, window, cx| {
                let next = on.then_some(DEFAULT_CEILING);
                let planned = |board: &Board, _: f64| Ok(set_ceiling(&board.project, next));
                apply(&models, Keep::Edit, planned, window, cx);
            }
        });
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(words("Limiter", theme::BODY, theme::TEXT).font_weight(theme::SEMIBOLD))
            .child(switch);
        let row = ceiling.map(|ceiling| {
            let shown = SharedString::from(with_unit(ceiling, 0.1, "dB"));
            let ends = (-12.0, 0.0);
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .h(px(28.0))
                .child(words("Ceiling", theme::SMALL, theme::TEXT_2).w(px(64.0)))
                .child(
                    Slider::new("ceiling-slider", "Ceiling", ends, ceiling, self.sends())
                        .step(0.5)
                        .default_value(DEFAULT_CEILING)
                        .shown(shown.clone()),
                )
                .child(
                    NumberField::new("ceiling", "Ceiling", ceiling, shown, self.sends())
                        .without_label()
                        .step(0.5)
                        .range(ends.0, ends.1)
                        .default_value(DEFAULT_CEILING)
                        .width(68.0),
                )
        });
        let note = match ceiling {
            Some(_) => "The loudest peaks stay under the ceiling, here and in every export.",
            None => "Loud peaks can distort in the export.",
        };
        div()
            .id("limiter-panel")
            .role(Role::Group)
            .aria_label("Limiter")
            .w(px(PANEL))
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(head)
            .children(row)
            .child(words(note, theme::SMALL, theme::TEXT_3).whitespace_normal())
    }
}

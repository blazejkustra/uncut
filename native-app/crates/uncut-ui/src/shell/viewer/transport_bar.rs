//! The time, the keys of playback, and how the picture shows.

use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::framing::Framing;
use super::volume::Volume;
use crate::assets::Icon;
use crate::commands::run;
use crate::desk::Models;
use crate::keymap::{Command, key_for};
use crate::number::{leading_zeros, timecode_text, typed_time};
use crate::parts::{Button, Entry, Item, Look as _, Popups, TextField, go_home, ring, words};
use crate::stage::Tool;
use crate::theme;

/// Of the parts, in points, with the gaps between them.
const ENDS: f32 = 32.0;
const TIME: f32 = 88.0;
const END_TIME: f32 = 92.0;
const CANVAS: f32 = 128.0;
const ZOOM: f32 = 64.0;
const BUTTON: f32 = theme::CONTROL + BETWEEN;
const BETWEEN: f32 = 4.0;

/// What a narrow bar goes without, the least important first. Each has a key or a menu too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Canvas,
    EndTime,
    Jumps,
    Edits,
    Hand,
    Steps,
    Area,
}

impl Part {
    const ALL: [Self; 7] = [
        Self::Canvas,
        Self::EndTime,
        Self::Jumps,
        Self::Edits,
        Self::Hand,
        Self::Steps,
        Self::Area,
    ];
}

/// The parts that are left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Fitted(Vec<Part>);

impl Fitted {
    fn into(width: f32) -> Self {
        let mut fitted = Self::default();
        while fitted.width() > width {
            let left = Part::ALL.into_iter().filter(|part| fitted.has(*part));
            let smaller = left.map(|part| fitted.without(part));
            let Some(smaller) = smaller.into_iter().find(|it| it.width() < fitted.width()) else {
                break;
            };
            fitted = smaller;
        }
        fitted
    }

    fn without(&self, part: Part) -> Self {
        Self([&self.0[..], &[part]].concat())
    }

    fn has(&self, part: Part) -> bool {
        !self.0.contains(&part)
    }

    /// The keys of playback stay in the middle, so the wider side counts twice.
    fn width(&self) -> f32 {
        let of = |part: Part, width: f32| if self.has(part) { width } else { 0.0 };
        let left = TIME + of(Part::EndTime, END_TIME) + of(Part::Canvas, CANVAS);
        let right = ZOOM + 2.0 * BUTTON + of(Part::Hand, BUTTON) + of(Part::Area, BUTTON);
        let pairs = [Part::Jumps, Part::Edits, Part::Steps].map(|part| of(part, 2.0 * BUTTON));
        ENDS + 2.0 * left.max(right) + BUTTON + pairs.iter().sum::<f32>()
    }
}

pub struct TransportBar {
    models: Models,
    framing: Entity<Framing>,
    fitted: Fitted,
    typing: Option<Entity<InputState>>,
}

impl TransportBar {
    pub fn new(models: Models, framing: Entity<Framing>, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.transport, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&framing, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        let mut had_hand = false;
        cx.observe(&models.stage, move |_, stage, cx| {
            let has_hand = stage.read(cx).tool == Tool::Hand;
            if had_hand != has_hand {
                had_hand = has_hand;
                cx.notify();
            }
        })
        .detach();
        let mut was_on = false;
        cx.observe(&models.talk, move |_, talk, cx| {
            let is_on = talk.read(cx).points_at_picture;
            if was_on != is_on {
                was_on = is_on;
                cx.notify();
            }
        })
        .detach();
        Self {
            models,
            framing,
            fitted: Fitted::default(),
            typing: None,
        }
    }

    pub fn fit(&mut self, width: f32, cx: &mut Context<Self>) {
        let fitted = Fitted::into(width);
        if self.fitted != fitted {
            self.fitted = fitted;
            cx.notify();
        }
    }

    fn type_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let transport = self.models.transport.read(cx);
        let now = timecode_text(transport.frame(), transport.fps());
        let input = cx.new(|cx| InputState::new(window, cx).default_value(now));
        cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            let goes = matches!(event, InputEvent::PressEnter { .. });
            if !(goes || matches!(event, InputEvent::Blur)) || this.typing.take().is_none() {
                return;
            }
            cx.notify();
            if goes {
                go_home(window, cx);
                let text = input.read(cx).value();
                this.models.transport.update(cx, |transport, cx| {
                    if let Some(frame) = typed_time(&text, transport.fps()) {
                        transport.seek(frame, cx);
                    }
                });
            }
        })
        .detach();
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.typing = Some(input);
        cx.notify();
    }

    fn time(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if let Some(input) = &self.typing {
            return div()
                .w(px(108.0))
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.typing = None;
                        go_home(window, cx);
                        cx.notify();
                    }
                }))
                .child(TextField::new("Time", input))
                .into_any_element();
        }
        let transport = self.models.transport.read(cx);
        let time = timecode_text(transport.frame(), transport.fps());
        let zeros = leading_zeros(&time);
        let (quiet, loud) = time.split_at(zeros);
        div()
            .id("time")
            .role(Role::Button)
            .aria_label("Time")
            .aria_value(time.clone())
            .tab_index(0)
            .flex()
            .px(px(4.0))
            .mx(px(-4.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_text()
            .focus_visible(ring)
            .hover(|style| style.bg(theme::HOVER))
            .type_size(theme::BODY)
            .figures()
            .on_click(cx.listener(|this, _, window, cx| this.type_time(window, cx)))
            .child(div().text_color(theme::DISABLED).child(quiet.to_string()))
            .child(div().text_color(theme::TEXT).child(loud.to_string()))
            .into_any_element()
    }

    fn end_time(&self, cx: &App) -> impl IntoElement + use<> {
        let transport = self.models.transport.read(cx);
        let board = self.models.session.read(cx).kept_board();
        let is_empty = board.is_none_or(|board| board.clips().next().is_none());
        // The player holds at least one frame.
        let end = if is_empty { 0.0 } else { transport.end() };
        let end = timecode_text(end, transport.fps());
        words(format!("/ {end}"), theme::BODY, theme::TEXT_3)
            .figures()
            .id("end-time")
            .role(Role::Label)
            .aria_label("End time")
            .aria_value(end)
    }

    fn canvas(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let board = self.models.session.read(cx).kept_board()?;
        let canvas = &board.project.canvas;
        let rate = canvas.fps;
        let size = format!("{}\u{d7}{}, {rate} fps", canvas.width, canvas.height);
        let shown = words(size.clone(), theme::SMALL, theme::TEXT_3).figures();
        Some(
            shown
                .id("canvas")
                .role(Role::Label)
                .aria_label(format!("Canvas {size}")),
        )
    }

    fn step(
        &self,
        id: &'static str,
        face: Icon,
        name: &'static str,
        command: Command,
        cx: &App,
    ) -> Button {
        let models = self.models.clone();
        Button::icon(id, face, name)
            .key(key_for(command, cx))
            .on_press(move |_, window, cx| run(command, &models, window, cx))
    }

    fn before(&self, cx: &App) -> Vec<Button> {
        let steps = [
            (
                Part::Jumps,
                "to-start",
                Icon::ToStart,
                "Go to start",
                Command::ToStart,
            ),
            (
                Part::Edits,
                "previous-edit",
                Icon::PreviousEdit,
                "Previous edit",
                Command::PreviousEdit,
            ),
            (
                Part::Steps,
                "frame-back",
                Icon::ChevronLeft,
                "Back one frame",
                Command::FrameBack,
            ),
        ];
        self.those_that_fit(steps, cx)
    }

    fn after(&self, cx: &App) -> Vec<Button> {
        let steps = [
            (
                Part::Steps,
                "frame-forward",
                Icon::ChevronRight,
                "Forward one frame",
                Command::FrameForward,
            ),
            (
                Part::Edits,
                "next-edit",
                Icon::NextEdit,
                "Next edit",
                Command::NextEdit,
            ),
            (
                Part::Jumps,
                "to-end",
                Icon::ToEnd,
                "Go to end",
                Command::ToEnd,
            ),
        ];
        self.those_that_fit(steps, cx)
    }

    fn those_that_fit(
        &self,
        steps: [(Part, &'static str, Icon, &'static str, Command); 3],
        cx: &App,
    ) -> Vec<Button> {
        let shown = steps.into_iter().filter(|step| self.fitted.has(step.0));
        shown
            .map(|(_, id, face, name, command)| self.step(id, face, name, command, cx))
            .collect()
    }

    fn controls(&self, cx: &App) -> impl IntoElement + use<> {
        let transport = self.models.transport.read(cx);
        let (face, name) = match transport.is_playing() {
            true => (Icon::Pause, "Pause"),
            false => (Icon::Play, "Play"),
        };
        let play = self
            .step("play", face, name, Command::Play, cx)
            .icon_size(14.0)
            .height(30.0)
            .round()
            .filled()
            .colour(theme::TEXT);
        div()
            .flex()
            .items_center()
            .gap(px(BETWEEN))
            .children(self.before(cx))
            .child(play)
            .children(self.after(cx))
    }

    /// How fast it plays, when that isn't the usual.
    fn rate(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let transport = self.models.transport.read(cx);
        let rate = transport.rate();
        let is_unusual = transport.is_playing() && rate != 1.0;
        is_unusual.then(|| words(crate::number::speed(rate), theme::SMALL, theme::TEXT_2))
    }

    fn hand(&self, cx: &App) -> Button {
        let is_on = self.models.stage.read(cx).tool == Tool::Hand;
        let next = if is_on {
            Command::ToolSelect
        } else {
            Command::ToolHand
        };
        let models = self.models.clone();
        Button::icon("preview-hand", Icon::Hand, "Move the picture about")
            .key(key_for(Command::ToolHand, cx))
            .colour(theme::TEXT_2)
            .selected(is_on)
            .on_press(move |_, window, cx| run(next, &models, window, cx))
    }

    fn point_at_area(&self, cx: &App) -> Button {
        let is_on = self.models.talk.read(cx).points_at_picture;
        let talk = self.models.talk.clone();
        Button::icon(
            "point-at-area",
            Icon::Area,
            "Point the agent at a part of the picture",
        )
        .colour(theme::TEXT_2)
        .selected(is_on)
        .on_press(move |_, _, cx| {
            talk.update(cx, |talk, cx| talk.point_at_picture(!is_on, cx));
        })
    }

    fn volume(&self, cx: &App) -> Button {
        let volume = self.models.transport.read(cx).volume();
        let face = if volume > 0.0 {
            Icon::Heard
        } else {
            Icon::Muted
        };
        let models = self.models.clone();
        Button::icon("preview-volume", face, "Preview volume")
            .colour(theme::TEXT_2)
            .on_press(move |press, window, cx| {
                let view = cx.new(|cx| Volume::new(&models, cx));
                Popups::panel_above(press, view.into(), window, cx);
            })
    }

    fn full_screen(&self, cx: &App) -> Button {
        let is_full = self.models.desk.read(cx).is_full();
        let (face, name) = match is_full {
            true => (Icon::LeaveFullScreen, "Leave full screen"),
            false => (Icon::FullScreen, "Full screen"),
        };
        let desk = self.models.desk.clone();
        Button::icon("full-screen", face, name).on_press(move |_, window, cx| {
            desk.update(cx, |desk, cx| desk.show_full(!is_full, window, cx));
        })
    }

    fn zoom_menu(&self, cx: &App) -> Button {
        let framing = *self.framing.read(cx);
        let zoom = framing.zoom;
        let name = |zoom: Option<f64>| match zoom {
            None => "Fit".to_string(),
            Some(zoom) => crate::number::percent(zoom),
        };
        let choice = self.framing.clone();
        Button::quiet("zoom-menu", name(zoom))
            .named("Preview size")
            .size(theme::SMALL)
            .colour(theme::TEXT_2)
            .chevron()
            .on_press(move |press, window, cx| {
                let set = |framing: Framing| {
                    let choice = choice.clone();
                    move |_: &mut Window, cx: &mut App| {
                        choice.update(cx, |now, cx| {
                            *now = framing;
                            cx.notify();
                        });
                    }
                };
                let sizes = [None, Some(0.5), Some(1.0), Some(2.0)];
                let entries = sizes.map(|it| {
                    let item = Item::new(name(it), set(framing.zoomed(it)));
                    item.checked(it == zoom).into()
                });
                let guides = Item::new("Guides", set(framing.with_guides(!framing.has_guides)))
                    .checked(framing.has_guides);
                let entries = entries.into_iter().chain([Entry::Line, guides.into()]);
                Popups::menu_above_right(press, entries.collect(), window, cx);
            })
    }
}

impl Render for TransportBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_waiting = self.models.transport.read(cx).is_waiting();
        let has = |part: Part| self.fitted.has(part);
        div()
            .id("transport")
            .role(Role::Toolbar)
            .aria_label("Playback")
            .size_full()
            .flex()
            .items_center()
            .px(px(16.0))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.time(cx))
                    .children(has(Part::EndTime).then(|| self.end_time(cx)))
                    .children(self.canvas(cx).filter(|_| has(Part::Canvas)))
                    .children(self.rate(cx))
                    .children(is_waiting.then(|| words("Loading", theme::SMALL, theme::TEXT_3))),
            )
            .child(self.controls(cx))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(BETWEEN))
                    .children(has(Part::Hand).then(|| self.hand(cx)))
                    .children(has(Part::Area).then(|| self.point_at_area(cx)))
                    .child(self.volume(cx))
                    .child(self.zoom_menu(cx))
                    .child(self.full_screen(cx))
                    .mr(px(-8.0)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_bar_loses_the_least_important_first() {
        assert_eq!(Fitted::into(1200.0), Fitted::default());
        assert_eq!(Fitted::into(784.0), Fitted(vec![Part::Canvas]));
        for width in 400..1200 {
            let fitted = Fitted::into(width as f32);
            assert!(fitted.width() <= width as f32, "{width}: {fitted:?}");
        }
        assert!(Fitted::into(560.0).has(Part::Steps));
        assert!(Fitted::into(400.0).has(Part::Area));
    }
}

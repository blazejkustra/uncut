//! The time, the keys of playback, and how the picture shows.

use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::volume::Volume;
use crate::assets::Icon;
use crate::commands::{run, seek_edit};
use crate::desk::Models;
use crate::keymap::Command;
use crate::number::{leading_zeros, timecode_text, typed_time};
use crate::parts::{Button, Item, Look as _, Popups, TextField, go_home, ring, words};
use crate::theme;

pub struct TransportBar {
    models: Models,
    zoom: Entity<Option<f64>>,
    typing: Option<Entity<InputState>>,
}

impl TransportBar {
    pub fn new(models: Models, zoom: Entity<Option<f64>>, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.transport, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&zoom, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            zoom,
            typing: None,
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

    fn controls(&self, cx: &App) -> impl IntoElement + use<> {
        let transport = self.models.transport.read(cx);
        let (is_playing, rate) = (transport.is_playing(), transport.rate());
        let (back, next, play) = (
            self.models.clone(),
            self.models.clone(),
            self.models.clone(),
        );
        let (face, name) = match is_playing {
            true => (Icon::Pause, "Pause"),
            false => (Icon::Play, "Play"),
        };
        let speed = (is_playing && rate != 1.0).then(|| {
            words(crate::number::speed(rate), theme::SMALL, theme::TEXT_2)
                .absolute()
                .left(px(96.0))
        });
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(7.0))
            .child(
                Button::icon("previous-edit", Icon::PreviousEdit, "Previous edit")
                    .key("↑")
                    .on_press(move |_, _, cx| seek_edit(&back, false, cx)),
            )
            .child(
                Button::icon("play", face, name)
                    .key("Space")
                    .icon_size(14.0)
                    .height(30.0)
                    .round()
                    .filled()
                    .colour(theme::TEXT)
                    .on_press(move |_, window, cx| run(Command::Play, &play, window, cx)),
            )
            .child(
                Button::icon("next-edit", Icon::NextEdit, "Next edit")
                    .key("↓")
                    .on_press(move |_, _, cx| seek_edit(&next, true, cx)),
            )
            .children(speed)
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
        let zoom = *self.zoom.read(cx);
        let name = |zoom: Option<f64>| match zoom {
            None => "Fit".to_string(),
            Some(zoom) => crate::number::percent(zoom),
        };
        let choice = self.zoom.clone();
        Button::quiet("zoom-menu", name(zoom))
            .named("Preview size")
            .size(theme::SMALL)
            .colour(theme::TEXT_2)
            .chevron()
            .on_press(move |press, window, cx| {
                let entries = [None, Some(0.5), Some(1.0), Some(2.0)].map(|it| {
                    let choice = choice.clone();
                    Item::new(name(it), move |_, cx| {
                        choice.update(cx, |zoom, cx| {
                            *zoom = it;
                            cx.notify();
                        });
                    })
                    .checked(it == zoom)
                    .into()
                });
                Popups::menu_above_right(press, entries.into(), window, cx);
            })
    }
}

impl Render for TransportBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_waiting = self.models.transport.read(cx).is_waiting();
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
                    .children(is_waiting.then(|| words("Loading", theme::SMALL, theme::TEXT_3))),
            )
            .child(self.controls(cx))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(self.volume(cx))
                    .child(self.zoom_menu(cx))
                    .child(self.full_screen(cx))
                    .mr(px(-8.0)),
            )
    }
}

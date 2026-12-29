//! The controls of a media in the viewer: back to the timeline, play, In and Out, and Add.

use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};

use super::strip::Grip;
use crate::assets::Icon;
use crate::commands::run;
use crate::desk::Models;
use crate::keymap::{Command, key_for};
use crate::number::seconds;
use crate::parts::{Button, Look as _, Popups, Toast, words};
use crate::shell::library::add_part_to_timeline;
use crate::shell::viewer::time_field::TimeField;
use crate::theme;
use crate::transport::Said;

/// The strip over the transport.
pub const SOURCE_STRIP: f32 = 40.0;

/// Of the column beside the strip, which stays as wide with marks as without.
const LENGTH: f32 = 88.0;

pub struct SourceBar {
    pub(super) models: Models,
    pub(super) grip: Option<Grip>,
    time: Entity<TimeField>,
    /// Of the strip.
    pub(super) width: f32,
}

impl SourceBar {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe_in(
            &models.transport,
            window,
            |_, _, said: &Said, window, cx| {
                Popups::toast(Toast::new(said.0), window, cx);
            },
        )
        .detach();
        let time = cx.new(|cx| TimeField::new(models.transport.clone(), cx));
        cx.observe(&models.transport, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            grip: None,
            time,
            width: 0.0,
        }
    }

    fn button(&self, button: Button, command: Command, cx: &App) -> Button {
        let models = self.models.clone();
        button
            .key(key_for(command, cx))
            .on_press(move |_, window, cx| run(command, &models, window, cx))
    }

    fn controls(&self, cx: &App) -> Div {
        let (face, name) = match self.models.transport.read(cx).runs() {
            true => (Icon::Pause, "Pause"),
            false => (Icon::Play, "Play"),
        };
        let play = Button::icon("source-play", face, name)
            .icon_size(14.0)
            .height(30.0)
            .round()
            .filled()
            .colour(theme::TEXT);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(7.0))
            .child(self.button(Button::quiet("mark-in", "In"), Command::MarkIn, cx))
            .child(self.button(play, Command::Play, cx))
            .child(self.button(Button::quiet("mark-out", "Out"), Command::MarkOut, cx))
    }

    fn add(&self, cx: &App) -> Button {
        let source = self.models.transport.read(cx).source();
        let is_marked = source.is_some_and(|source| source.part().is_some());
        let models = self.models.clone();
        Button::primary(
            "source-add",
            if is_marked { "Add In to Out" } else { "Add" },
        )
        .on_press(move |_, window, cx| {
            let source = models.transport.read(cx).source();
            let source = source.map(|source| (source.media.clone(), source.part()));
            if let Some((media, part)) = source {
                add_part_to_timeline(&models, &media, part, window, cx);
            }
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

    /// The time, the strip and the length of what would be added.
    fn times(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let transport = self.models.transport.read(cx);
        let (source, fps) = (transport.source()?, transport.fps());
        let (from, to) = source.span();
        let is_marked = source.part().is_some();
        let length = words(seconds((to - from) / fps), theme::SMALL, theme::TEXT_2).figures();
        let models = self.models.transport.clone();
        let clear = Button::icon("source-clear", Icon::Close, "Clear In and Out")
            .height(theme::DENSE)
            .icon_size(12.0)
            .colour(theme::TEXT_2)
            .disabled((!is_marked).then_some("Nothing is marked"))
            .on_press(move |_, _, cx| {
                models.update(cx, |transport, cx| transport.clear_source_marks(cx));
            });
        let row = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.0))
            .h(px(SOURCE_STRIP))
            .px(px(16.0))
            .child(div().flex_none().child(self.time.clone()))
            .children(self.strip(cx))
            .child(
                div()
                    .w(px(LENGTH))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_end()
                    .child(length)
                    .child(clear),
            );
        Some(row.into_any_element())
    }
}

impl Render for SourceBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(source) = self.models.transport.read(cx).source() else {
            return div().into_any_element();
        };
        let (name, is_still) = (source.media.name.clone(), source.is_still());
        let back = Button::quiet("source-back", "Timeline")
            .named("Back to the timeline")
            .with_icon(Icon::Back);
        let back = self.button(back, Command::Deselect, cx);
        let beside = || div().flex_1().min_w_0().flex().items_center().gap(px(8.0));
        let bar = div()
            .flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .gap(px(8.0))
            .px(px(16.0))
            .child(
                beside()
                    .child(div().flex_none().ml(px(-8.0)).child(back))
                    .child(words(name, theme::SMALL, theme::TEXT_2).truncate()),
            )
            .children((!is_still).then(|| self.controls(cx)))
            .child(
                beside()
                    .flex_row_reverse()
                    .flex_wrap()
                    .h(px(theme::CONTROL))
                    .overflow_hidden()
                    .child(self.add(cx))
                    .child(self.full_screen(cx)),
            );
        let times = match is_still {
            true => Some(div().flex_none().h(px(SOURCE_STRIP)).into_any_element()),
            false => self.times(cx),
        };
        div()
            .id("source-bar")
            .role(Role::Toolbar)
            .aria_label("Source")
            .size_full()
            .flex()
            .flex_col()
            .children(times)
            .child(bar)
            .into_any_element()
    }
}

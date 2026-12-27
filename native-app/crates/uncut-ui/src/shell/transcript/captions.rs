//! How the captions are made: the way words show, and their look.

use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_core::captions::{CaptionStyle, MODES, mode_name};

use crate::desk::Models;
use crate::parts::{Button, Look as _, Popups, Select, words};
use crate::preferences::preferences;
use crate::shell::inspector::LOOKS;
use crate::theme;

const WIDTH: f32 = 280.0;

pub struct MakeCaptions {
    models: Models,
    is_remade: bool,
}

impl MakeCaptions {
    pub fn new(models: Models, is_remade: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.words, |_, _, cx| cx.notify()).detach();
        Self { models, is_remade }
    }

    fn mode(&self, cx: &Context<Self>) -> Select {
        let chosen = self.models.words.read(cx).captions.mode;
        let model = self.models.words.clone();
        Select::new(
            "caption-mode",
            "How words show",
            MODES.map(mode_name),
            MODES.iter().position(|mode| *mode == chosen),
            move |index, _, cx| {
                model.update(cx, |model, cx| {
                    model.captions.mode = MODES[index];
                    cx.notify();
                });
            },
        )
    }

    fn look(&self, cx: &Context<Self>) -> Select {
        let look = &self.models.words.read(cx).captions.look;
        let style = preferences(cx).caption_style.as_deref();
        let style = style.and_then(CaptionStyle::find);
        let model = self.models.words.clone();
        let select = Select::new(
            "caption-look",
            "Look of the captions",
            LOOKS.map(|(_, name)| name),
            LOOKS.iter().position(|(id, _)| id == look),
            move |index, _, cx| {
                model.update(cx, |model, cx| {
                    model.captions.look = LOOKS[index].0.to_string();
                    cx.notify();
                });
            },
        );
        match style {
            Some(style) => select
                .shown(style.name)
                .disabled(Some("New captions get your default style, set in Settings")),
            None => select,
        }
    }
}

fn row(name: &'static str, control: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .h(px(32.0))
        .child(words(name, theme::BODY, theme::TEXT_2))
        .child(control)
}

impl Render for MakeCaptions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, label, says) = match self.is_remade {
            true => (
                "Remake captions",
                "Remake",
                "Your fixes stay when the transcript is the same.",
            ),
            false => (
                "Make captions",
                "Make",
                "They go on their own track, over every word that is read.",
            ),
        };
        let model = self.models.words.clone();
        let make = Button::primary("make-captions-now", label)
            .named(title)
            .disabled(self.models.words.read(cx).obstacle(cx))
            .on_press(move |_, window, cx| {
                Popups::close_panel_of(window, cx);
                model.update(cx, |model, cx| model.make_captions(window, cx));
            });
        div()
            .id("make-captions-panel")
            .role(Role::Dialog)
            .aria_label(title)
            .popover()
            .rounded(theme::RADIUS_BLOCK)
            .w(px(WIDTH))
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(words(title, theme::BODY, theme::TEXT).font_weight(theme::SEMIBOLD))
            .child(row("Words", self.mode(cx)))
            .child(row("Look", self.look(cx)))
            .child(
                words(says, theme::SMALL, theme::TEXT_3)
                    .whitespace_normal()
                    .py(px(6.0)),
            )
            .child(div().flex().justify_end().child(make))
    }
}

use gpui::{
    Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px,
};

use crate::assets::Icon;
use crate::desk::Models;
use crate::number::percent;
use crate::parts::{Button, Change, Look as _, Slider, words};
use crate::theme;
use crate::transport::Transport;

/// How loud the preview is. No file and no export knows of it.
pub struct Volume {
    transport: Entity<Transport>,
}

impl Volume {
    pub fn new(models: &Models, cx: &mut Context<Self>) -> Self {
        let transport = models.transport.clone();
        cx.observe(&transport, |_, _, cx| cx.notify()).detach();
        Self { transport }
    }
}

impl Render for Volume {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let volume = self.transport.read(cx).volume();
        let is_heard = volume > 0.0;
        let (face, name) = match is_heard {
            true => (Icon::Heard, "Mute the preview"),
            false => (Icon::Muted, "Unmute the preview"),
        };
        let muted = self.transport.clone();
        let mute = Button::icon("mute-preview", face, name).on_press(move |_, _, cx| {
            muted.update(cx, Transport::toggle_mute);
        });
        let turned = self.transport.clone();
        let value = f64::from(volume);
        let slider = Slider::new(
            "volume",
            "Preview volume",
            (0.0, 1.0),
            value,
            move |to, _, cx| {
                if let Change::Set(to) | Change::Drag(to) = to {
                    turned.update(cx, |it, cx| it.set_volume(to as f32, cx));
                }
            },
        );
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .pl(px(6.0))
            .pr(px(12.0))
            .py(px(6.0))
            .child(mute)
            .child(slider.width(140.0).shown(percent(value)))
            .child(
                words(percent(value), theme::SMALL, theme::TEXT_2)
                    .figures()
                    .w(px(40.0))
                    .text_right(),
            )
    }
}

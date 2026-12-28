//! The line of a take that Uncut couldn't add before it ended.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_protocol::UnfinishedTake;

use crate::number;
use crate::parts::{Button, words};
use crate::recording::Recording;
use crate::theme;

pub struct Unfinished {
    recording: Entity<Recording>,
    shown: Vec<UnfinishedTake>,
    stands_out: bool,
}

impl Unfinished {
    pub fn new(recording: &Entity<Recording>, cx: &mut Context<Self>) -> Self {
        cx.observe(recording, |this, recording, cx| {
            let recording = recording.read(cx);
            let (now, stands_out) = (recording.unfinished(), recording.points_at_unfinished());
            if this.shown != now || this.stands_out != stands_out {
                this.shown = now.to_vec();
                this.stands_out = stands_out;
                cx.notify();
            }
        })
        .detach();
        Self {
            recording: recording.clone(),
            shown: Vec::new(),
            stands_out: false,
        }
    }
}

impl Render for Unfinished {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let takes = self.shown.iter();
        let takes = takes.map(|take| notice(take, self.stands_out, &self.recording));
        div().flex_none().flex().flex_col().children(takes)
    }
}

fn notice(take: &UnfinishedTake, stands_out: bool, recording: &Entity<Recording>) -> AnyElement {
    let text = format!("Unfinished take, {}", number::clock(take.seconds));
    let id = |part: &str| SharedString::from(format!("{part} {}", take.id));
    let (adds, added) = (recording.clone(), take.id.clone());
    let add = Button::quiet(id("add"), "Add")
        .named(format!("Add {}", take.id))
        .height(theme::DENSE)
        .on_press(move |_, window, cx| {
            adds.update(cx, |it, cx| it.add_unfinished(added.clone(), window, cx));
        });
    let (deletes, deleted) = (recording.clone(), take.id.clone());
    let delete = Button::quiet(id("delete"), "Delete")
        .named(format!("Delete {}", take.id))
        .colour(theme::TEXT_2)
        .height(theme::DENSE)
        .on_press(move |_, window, cx| {
            deletes.update(cx, |it, cx| it.delete_unfinished(&deleted, window, cx));
        });
    div()
        .id(id("unfinished"))
        .role(Role::Status)
        .aria_label(text.clone())
        .flex()
        .flex_none()
        .items_center()
        .mx(px(12.0))
        .mb(px(8.0))
        .h(px(32.0))
        .pl(px(9.0))
        .pr(px(3.0))
        .rounded(theme::RADIUS_CONTROL)
        .border_1()
        .border_color(theme::RAISED)
        .bg(theme::RAISED)
        .when(stands_out, |it| {
            it.border_color(theme::ACCENT).bg(theme::GHOST)
        })
        .child(
            words(text, theme::SMALL, theme::TEXT)
                .flex_1()
                .min_w_0()
                .truncate(),
        )
        .child(delete)
        .child(add)
        .into_any_element()
}

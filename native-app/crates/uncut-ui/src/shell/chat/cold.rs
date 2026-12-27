//! A long chat that rested says what its next message costs, before it is written.

use std::time::Instant;

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::Chat;
use crate::agent::{Cooling, Order, Status};
use crate::assets::Icon;
use crate::parts::{Button, words};
use crate::theme;

fn line(cooling: &Cooling) -> String {
    let tokens = format!("{}k", (cooling.tokens / 1000.0).round());
    let price = cooling.dollars.map(|it| format!(", for about ${it:.2}"));
    let price = price.unwrap_or_default();
    format!(
        "This chat rested for over an hour. The next message reads {tokens} tokens again{price}."
    )
}

impl Chat {
    pub(super) fn cold(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let agent = self.agent(cx).filter(|it| it.status == Status::Idle)?;
        let cooling = agent.cooling.clone()?;
        let is_told = self.is_told.as_ref() == Some(&cooling.answer);
        if is_told || agent.shows_older_chat() || cooling.forgotten_at > Instant::now() {
            return None;
        }
        let order = |id: &'static str, name: &'static str, order: fn(String) -> Order| {
            let talk = self.models.talk.clone();
            Button::quiet(id, name)
                .size(theme::SMALL)
                .height(theme::DENSE)
                .on_press(move |_, _, cx| talk.read(cx).order_agent(order))
        };
        let compact = order("compact-cold", "Compact", |agent| Order::Compact { agent });
        let new = order("new-instead", "New chat", |agent| Order::NewChat { agent });
        let text = line(&cooling);
        let close = Button::icon("forget-cold", Icon::Close, "Close")
            .icon_size(12.0)
            .height(theme::DENSE)
            .on_press(cx.listener(move |this, _, _, cx| {
                this.is_told = Some(cooling.answer.clone());
                cx.notify();
            }));
        let buttons = div().flex().ml(px(-8.0)).child(compact).child(new);
        let row = div()
            .id("cold")
            .role(Role::Note)
            .aria_label(text.clone())
            .flex()
            .items_start()
            .gap(px(8.0))
            .px(px(4.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(words(text, theme::SMALL, theme::TEXT_2).whitespace_normal())
                    .child(buttons),
            )
            .child(close);
        Some(row.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_dollars_only_when_a_key_pays() {
        let mut cooling = Cooling {
            answer: "a".into(),
            forgotten_at: Instant::now(),
            tokens: 450_000.0,
            dollars: None,
        };
        assert!(line(&cooling).ends_with("reads 450k tokens again."));
        cooling.dollars = Some(3.6);
        assert!(line(&cooling).ends_with("again, for about $3.60."));
    }
}

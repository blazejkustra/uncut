//! What a change on the shelf means for the rest of the window.

use gpui::{Context, Window};

use crate::agent::Order;
use crate::desk::Models;
use crate::kits::{Kits, OtherSkills, Repaint, ToChat};
use crate::shell::Shell;
use crate::transport::Transport;

impl Shell {
    pub(in crate::shell) fn connect_kits(
        models: &Models,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(
            &models.kits,
            window,
            |this, _, more: &ToChat, window, cx| {
                this.write_message(window, cx);
                let composer = this.chat.read(cx).composer.clone();
                composer.update(cx, |composer, cx| {
                    composer.restore(&more.text, &more.chips, window, cx);
                });
            },
        )
        .detach();
        cx.subscribe(&models.kits, |this, _, _: &Repaint, cx| {
            this.models.transport.update(cx, Transport::show_again);
        })
        .detach();
        cx.subscribe(&models.kits, |this, _, _: &OtherSkills, cx| {
            this.models
                .talk
                .update(cx, |talk, _| talk.order(Order::ReadSkills));
        })
        .detach();
        let mut at_work = 0;
        cx.observe(&models.talk, move |this, talk, cx| {
            let before = std::mem::replace(&mut at_work, talk.read(cx).at_work());
            if at_work < before {
                this.models.kits.update(cx, Kits::read);
            }
        })
        .detach();
    }
}

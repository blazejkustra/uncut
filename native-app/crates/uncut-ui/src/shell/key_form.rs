//! The key of a service, pasted where it is missing.

use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_protocol::KeyProvider;

use crate::making::service_name;
use crate::parts::{Button, TextField, words};
use crate::settings::{Page, open_settings};
use crate::setup::{Secret, SetupOrder, machine, order};
use crate::theme;

pub struct KeyForm {
    provider: KeyProvider,
    key: Entity<InputState>,
}

impl KeyForm {
    pub fn new(provider: KeyProvider, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&machine(cx), |_, _, cx| cx.notify()).detach();
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste the key")
                .masked(true)
        });
        cx.subscribe_in(&key, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.store(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        })
        .detach();
        Self { provider, key }
    }

    /// What was typed for another service goes.
    pub fn ask_for(&mut self, provider: KeyProvider, window: &mut Window, cx: &mut Context<Self>) {
        if self.provider != provider {
            self.provider = provider;
            self.clear(window, cx);
        }
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.key.update(cx, |key, cx| key.set_value("", window, cx));
        cx.notify();
    }

    fn store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key.read(cx).value().trim().to_string();
        self.clear(window, cx);
        if !key.is_empty() {
            let (service, key) = (service_id(self.provider), Secret(key));
            order(SetupOrder::StoreKey { service, key }, cx);
        }
    }
}

fn service_id(provider: KeyProvider) -> &'static str {
    match provider {
        KeyProvider::OpenAi => "openai",
        KeyProvider::Google => "google",
        KeyProvider::ElevenLabs => "elevenlabs",
        KeyProvider::Freesound => "freesound",
    }
}

impl Render for KeyForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let service = service_name(self.provider);
        let is_empty = self.key.read(cx).value().trim().is_empty();
        let save = Button::secondary("save-key", "Save")
            .disabled(is_empty.then_some("Paste the key first"))
            .on_press(cx.listener(|this, _, window, cx| this.store(window, cx)));
        let field = TextField::new(format!("Key for {service}"), &self.key);
        let row = div()
            .flex()
            .gap(px(6.0))
            .child(div().flex_1().min_w_0().child(field))
            .child(save);
        let state = machine(cx).read(cx).state().clone();
        let problem = state.problem.as_ref().map(|problem| {
            words(problem.text.clone(), theme::SMALL, theme::ERROR).whitespace_normal()
        });
        let text = format!("Uses your own {service} key. It goes to {service} alone.");
        let text = words(text, theme::SMALL, theme::TEXT_3).whitespace_normal();
        let all = Button::secondary("all-keys", "All keys")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(|_, _, cx| open_settings(Page::Agent, cx));
        let about = div()
            .flex()
            .items_start()
            .gap(px(4.0))
            .child(text.flex_1().min_w_0())
            .child(all);
        div()
            .id("missing-key")
            .role(Role::Group)
            .aria_label(format!("{service} key"))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(row)
            .children(problem)
            .child(about)
    }
}

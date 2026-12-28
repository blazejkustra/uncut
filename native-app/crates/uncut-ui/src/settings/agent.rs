//! The Agent page: the programs agents run in, the keys of services, and agents from outside.

use gpui::{
    AppContext as _, Context, Focusable as _, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::Settings;
use super::plugins::problem_of;
use super::programs::{agents, tools};
use super::rows::{Group, Row, row};
use crate::parts::{Button, TextField};
use crate::setup::{Secret, ServiceKey, SetupOrder, machine, order};

impl Settings {
    fn type_key(&mut self, service: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste the key")
                .masked(true)
        });
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.store_key(cx);
            }
        })
        .detach();
        let field = input.read(cx).focus_handle(cx);
        window.focus(&field, cx);
        self.service = Some((service, input));
        cx.notify();
    }

    fn store_key(&mut self, cx: &mut Context<Self>) {
        let Some((service, input)) = self.service.take() else {
            return;
        };
        let key = input.read(cx).value().trim().to_string();
        if !key.is_empty() {
            let key = Secret(key);
            order(SetupOrder::StoreKey { service, key }, cx);
        }
        cx.notify();
    }

    fn service(&self, key: &ServiceKey, cx: &Context<Self>) -> Row {
        let id = key.id;
        let button = |what: &str, label: &'static str| {
            Button::secondary(SharedString::from(format!("{id} {what}")), label)
                .named(format!("{label} for {}", key.name))
        };
        let typed = self.service.as_ref().filter(|(service, _)| *service == id);
        let controls = match typed {
            Some((_, input)) => {
                let field = TextField::new(format!("Key for {}", key.name), input);
                let save = Button::primary("save-key", "Save")
                    .on_press(cx.listener(|this, _, _, cx| this.store_key(cx)));
                vec![
                    div().w(px(200.0)).child(field).into_any_element(),
                    save.into_any_element(),
                ]
            }
            None => {
                let add = if key.is_stored {
                    "Replace key"
                } else {
                    "Add key"
                };
                let add = button("add", add)
                    .on_press(cx.listener(move |this, _, window, cx| {
                        this.type_key(id, window, cx);
                    }))
                    .into_any_element();
                let forget = key.is_stored.then(|| {
                    button("forget", "Remove key")
                        .on_press(move |_, _, cx| order(SetupOrder::ForgetKey(id), cx))
                        .into_any_element()
                });
                forget.into_iter().chain([add]).collect()
            }
        };
        let place = match (key.is_stored, key.is_only_kept_open) {
            (false, _) => "",
            (true, false) => " Stored in the Keychain.",
            (true, true) => " Kept until Uncut quits.",
        };
        let note = key.note.iter().map(|note| format!(" {note}"));
        let note: String = note.collect();
        let about = format!("{}.{place}{note}", key.gives);
        let controls = div().flex().items_center().gap(px(8.0)).children(controls);
        row(key.name, about, controls)
    }

    pub(super) fn agent(&self, cx: &Context<Self>) -> Vec<Group> {
        let state = machine(cx).read(cx).state().clone();
        let keys: Vec<Row> = state.keys.iter().map(|key| self.service(key, cx)).collect();
        let mut groups = vec![agents(cx)];
        groups.extend(problem_of(&state));
        if !keys.is_empty() {
            let is_forgotten = state.keys.iter().any(|key| key.is_only_kept_open);
            groups.push(Group::new("Keys", keys).note(match is_forgotten {
                true => "Uncut can't reach the Keychain, so keys are gone when it quits.",
                false => {
                    "Only for what makes sounds and pictures. Each key goes to its service alone."
                }
            }));
        }
        groups.push(tools(cx));
        groups.extend(state.outside.as_ref().map(|it| self.outside(it, cx)));
        groups
    }
}

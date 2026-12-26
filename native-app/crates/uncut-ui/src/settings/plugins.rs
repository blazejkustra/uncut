//! The Plugins page: what is here, what the catalog has, and what each may do.

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::Settings;
use super::rows::{Group, Row, free, row, strip};
use crate::parts::{Button, Switch, words};
use crate::setup::{Plugin, PluginState, SetupOrder, machine};
use crate::theme;

const GUIDE: &str = "https://github.com/blazejkustra/uncut/blob/main/CONTRIBUTING.md#plugins";

fn order(what: SetupOrder, cx: &gpui::App) {
    machine(cx).read(cx).order(what);
}

fn said(plugin: &Plugin, text: &'static str) -> AnyElement {
    words(text, theme::SMALL, theme::TEXT_3)
        .id(SharedString::from(format!("{} state", plugin.id)))
        .role(Role::Status)
        .aria_label(format!("{}, {text}", plugin.name))
        .into_any_element()
}

impl Settings {
    /// Nothing of a plugin runs before the user said yes to what it asks for.
    fn ask(&mut self, id: String, cx: &mut Context<Self>) {
        self.asking = Some(id);
        cx.notify();
    }

    fn controls(&self, plugin: &Plugin, cx: &Context<Self>) -> AnyElement {
        let id = plugin.id.clone();
        let named = |what: &str| SharedString::from(format!("{id} {what}"));
        let asks = {
            let id = id.clone();
            cx.listener(move |this, _: &crate::parts::Press, _, cx| this.ask(id.clone(), cx))
        };
        let remove = {
            let id = id.clone();
            Button::quiet(named("remove"), "Remove")
                .named(format!("Remove {}", plugin.name))
                .colour(theme::TEXT_2)
                .on_press(move |_, _, cx| order(SetupOrder::RemovePlugin(id.clone()), cx))
        };
        match &plugin.state {
            PluginState::BuiltIn => said(plugin, "Built in"),
            PluginState::Installing => said(plugin, "Installing"),
            PluginState::Offered => Button::secondary(named("install"), "Install")
                .named(format!("Install {}", plugin.name))
                .on_press(asks)
                .into_any_element(),
            PluginState::Broken(_) => remove.into_any_element(),
            PluginState::On | PluginState::Off => {
                let is_on = plugin.state == PluginState::On;
                let view = cx.entity();
                let switch = Switch::new(named("on"), plugin.name.clone(), is_on, {
                    move |on, _, cx| match on {
                        true => view.update(cx, |this, cx| this.ask(id.clone(), cx)),
                        false => order(SetupOrder::StopPlugin(id.clone()), cx),
                    }
                });
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(remove)
                    .child(switch)
                    .into_any_element()
            }
        }
    }

    fn plugin(&self, plugin: &Plugin, cx: &Context<Self>) -> Row {
        let by = format!("{}, {}", plugin.author, plugin.version);
        let name = div()
            .flex()
            .items_baseline()
            .gap(px(8.0))
            .child(words(plugin.name.clone(), theme::BODY, theme::TEXT))
            .child(words(by, theme::SMALL, theme::TEXT_3));
        let (about, ink) = match &plugin.state {
            PluginState::Broken(problem) => (problem.clone(), theme::ERROR),
            _ => (plugin.about.clone(), theme::TEXT_2),
        };
        let text = div()
            .flex_1()
            .min_w_0()
            .child(name)
            .child(words(about, theme::SMALL, ink).whitespace_normal());
        let line = div()
            .flex()
            .items_center()
            .gap(px(16.0))
            .py(px(7.0))
            .child(text)
            .child(self.controls(plugin, cx));
        let is_asking = self.asking.as_ref() == Some(&plugin.id);
        let view = div()
            .child(line)
            .children(is_asking.then(|| self.question(plugin, cx)));
        let words = format!("{} {}", plugin.author, plugin.about);
        free(plugin.name.clone(), words, view.into_any_element())
    }

    fn question(&self, plugin: &Plugin, cx: &Context<Self>) -> AnyElement {
        let asks = match plugin.asks.is_empty() {
            true => "It asks for nothing.".to_string(),
            false => plugin.asks.join(" "),
        };
        let id = plugin.id.clone();
        let allow = Button::primary("allow-plugin", "Allow").on_press(cx.listener(
            move |this, _, _, cx| {
                this.asking = None;
                order(SetupOrder::AllowPlugin(id.clone()), cx);
                cx.notify();
            },
        ));
        let cancel =
            Button::quiet("deny-plugin", "Cancel").on_press(cx.listener(|this, _, _, cx| {
                this.asking = None;
                cx.notify();
            }));
        let answers = vec![allow.into_any_element(), cancel.into_any_element()];
        strip("plugin-asks", asks, answers)
    }

    pub(super) fn plugins(&self, cx: &Context<Self>) -> Vec<Group> {
        let state = machine(cx).read(cx).state().clone();
        let is_offered =
            |it: &&Plugin| matches!(it.state, PluginState::Offered | PluginState::Installing);
        let rows = |plugins: Vec<&Plugin>| {
            let rows = plugins.into_iter().map(|it| self.plugin(it, cx));
            rows.collect::<Vec<Row>>()
        };
        let (offered, here): (Vec<_>, Vec<_>) = state.plugins.iter().partition(is_offered);
        let guide = Button::quiet("plugin-guide", "Read the guide")
            .named("Read how to make a plugin")
            .on_press(|_, _, cx| cx.open_url(GUIDE));
        let mut groups = Vec::new();
        if let Some(problem) = &state.problem {
            let problem = strip("plugin-problem", problem.clone(), Vec::new());
            groups.push(Group::untitled(vec![free("Problem", "", problem)]));
        }
        groups.push(Group::new("Here", rows(here)));
        if !offered.is_empty() {
            let catalog = Group::new("In the catalog", rows(offered));
            groups.push(catalog.note("You see what one asks for before anything of it runs."));
        }
        let own = row(
            "Make one",
            "Looks, components, effects, checks and tools for agents.",
            guide,
        );
        groups.push(Group::new("Your own", vec![own]));
        groups
    }
}

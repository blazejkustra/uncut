//! The Plugins page: what is here, what the catalog has, and what each may do.

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, point, px, svg,
};

use uncut_model::{JsonField as _, Project};

use super::rows::{Group, Row, free, row};
use super::{Settings, add_plugin, allow_plugin};
use crate::assets::Icon;
use crate::parts::{Button, Notice, Switch, words};
use crate::routing::shells;
use crate::setup::{Adds, Plugin, PluginState, SetupOrder, SetupState, Terms, machine, order};
use crate::theme;

/// Why the last order wasn't done, and the way to have it done all the same.
pub fn problem_of(state: &SetupState) -> Option<Group> {
    let problem = state.problem.as_ref()?;
    let anyway = problem.anyway.clone().map(|wanted| {
        Button::secondary("anyway", "Do it anyway")
            .on_press(move |_, _, cx| order(wanted.clone(), cx))
    });
    let shown = Notice::new("problem", problem.text.clone())
        .help(anyway)
        .beside()
        .into_any_element();
    Some(Group::untitled(vec![free("Problem", "", shown)]))
}

fn said(plugin: &Plugin, text: &'static str) -> AnyElement {
    words(text, theme::SMALL, theme::TEXT_3)
        .id(SharedString::from(format!("{} state", plugin.id)))
        .role(Role::Status)
        .aria_label(format!("{}, {text}", plugin.name))
        .into_any_element()
}

const KEPT: &str = "The open project uses it, and keeps its effects when you remove the plugin.";

/// Its effects and colour looks go by their ids, which begin with the plugin's, and so do the
/// scripts of its components. A text only has the values of its look.
fn uses(project: &Project, plugin: &str) -> bool {
    let text = project.to_value().to_string();
    let ids = [format!("\"{plugin}."), format!("\"graphics/{plugin}.")];
    ids.iter().any(|id| text.contains(id))
}

fn is_in_use(plugin: &str, cx: &App) -> bool {
    shells(cx).iter().any(|(_, shell)| {
        let session = shell.read(cx).models.session.read(cx);
        let board = session.kept_board();
        board.is_some_and(|board| uses(&board.project, plugin))
    })
}

fn controls(plugin: &Plugin, cx: &Context<Settings>) -> AnyElement {
    let id = plugin.id.clone();
    let named = |what: &str| SharedString::from(format!("{id} {what}"));
    let remove = {
        let id = id.clone();
        Button::quiet(named("remove"), "Remove")
            .named(format!("Remove {}", plugin.name))
            .colour(theme::TEXT_2)
            .on_press(move |_, _, cx| order(SetupOrder::RemovePlugin(id.clone()), cx))
    };
    match &plugin.state {
        PluginState::BuiltIn => said(plugin, "Built in"),
        PluginState::Installing => said(plugin, "Getting it"),
        PluginState::Offered => Button::secondary(named("get"), "Get")
            .named(format!("Get {}", plugin.name))
            .on_press(cx.listener(move |this, _, _, cx| {
                this.wanted_plugin = Some(id.clone());
                order(SetupOrder::GetPlugin(id.clone()), cx);
                cx.notify();
            }))
            .into_any_element(),
        PluginState::Broken(_) => remove.into_any_element(),
        PluginState::On | PluginState::Off => {
            let is_on = plugin.state == PluginState::On;
            let switch = Switch::new(named("on"), plugin.name.clone(), is_on, {
                move |on, window, cx| match on {
                    true => allow_plugin::open(&id, window, cx),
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

/// "Adds 2 text looks, 1 effect".
fn added(terms: &Terms) -> String {
    let counted = |(kind, names): &(Adds, Vec<String>)| {
        let (one, more) = kind.counted();
        match names.len() {
            1 => format!("1 {one}"),
            count => format!("{count} {more}"),
        }
    };
    let adds: Vec<String> = terms.adds.iter().map(counted).collect();
    match adds.is_empty() {
        true => String::new(),
        false => format!("Adds {}", adds.join(", ")),
    }
}

/// The plugin's own icon in the colour of the text, or the one that all have.
fn sign(plugin: &Plugin) -> impl IntoElement + use<> {
    let path = plugin.icon.clone().map(SharedString::from);
    svg()
        .path(path.unwrap_or_else(|| Icon::Plugins.path().into()))
        .size(px(20.0))
        .flex_none()
        .text_color(theme::TEXT_2)
}

fn plugin(plugin: &Plugin, cx: &Context<Settings>) -> Row {
    let made = [plugin.author.as_str(), plugin.version.as_str()];
    let made: Vec<&str> = made.into_iter().filter(|it| !it.is_empty()).collect();
    let name = div()
        .flex()
        .items_baseline()
        .gap(px(8.0))
        .child(words(plugin.name.clone(), theme::BODY, theme::TEXT))
        .child(words(made.join(", "), theme::SMALL, theme::TEXT_3).truncate());
    let about_id = SharedString::from(format!("{} about", plugin.id));
    let about = match &plugin.state {
        PluginState::Broken(problem) => Notice::new(about_id, problem.clone()).into_any_element(),
        _ => words(plugin.about.clone(), theme::SMALL, theme::TEXT_2)
            .id(about_id)
            .role(Role::Note)
            .aria_label(plugin.about.clone())
            .whitespace_normal()
            .into_any_element(),
    };
    let text = div().flex_1().min_w_0().child(name).child(about);
    let line = |what: &str, text: String| {
        words(text.clone(), theme::SMALL, theme::TEXT_3)
            .id(SharedString::from(format!("{} {what}", plugin.id)))
            .role(Role::Note)
            .aria_label(text)
            .whitespace_normal()
    };
    let added = added(&plugin.terms);
    let is_here = matches!(plugin.state, PluginState::On | PluginState::Off);
    let text = text
        .children((!added.is_empty()).then(|| line("adds", added)))
        .children((is_here && is_in_use(&plugin.id, cx)).then(|| line("use", KEPT.to_string())));
    let line = div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .py(px(7.0))
        .child(sign(plugin))
        .child(text)
        .child(controls(plugin, cx));
    let words = format!("{} {}", plugin.author, plugin.about);
    free(plugin.name.clone(), words, line.into_any_element())
}

impl Settings {
    /// A plugin that was just brought here says at once what it asks for.
    pub(super) fn ask_for_wanted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wanted) = &self.wanted_plugin else {
            return;
        };
        let state = machine(cx).read(cx).state().clone();
        let mut plugins = state.plugins.iter();
        let found = plugins.find(|it| it.id == *wanted).map(|it| &it.state);
        match found {
            Some(PluginState::Off) => {
                let id = std::mem::take(&mut self.wanted_plugin).unwrap_or_default();
                window.defer(cx, move |window, cx| allow_plugin::open(&id, window, cx));
            }
            Some(PluginState::On) => self.wanted_plugin = None,
            _ if state.problem.is_some() => self.wanted_plugin = None,
            _ => {}
        }
    }

    /// One is being added from a folder or from git.
    pub(super) fn await_new_plugin(&mut self, cx: &mut Context<Self>) {
        let state = machine(cx).read(cx).state().clone();
        let known = state.plugins.iter().map(|it| it.id.clone());
        self.known_plugins = Some(known.collect());
    }

    pub(super) fn find_new_plugin(&mut self, cx: &mut Context<Self>) {
        let Some(known) = &self.known_plugins else {
            return;
        };
        let state = machine(cx).read(cx).state().clone();
        let new = state.plugins.iter().find(|it| !known.contains(&it.id));
        if let Some(new) = new {
            self.wanted_plugin = Some(new.id.clone());
            self.known_plugins = None;
        }
    }

    pub(super) fn show_guide(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shows_guide = on;
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub(super) fn plugins(&self, cx: &Context<Self>) -> Vec<Group> {
        let state = machine(cx).read(cx).state().clone();
        let is_offered =
            |it: &&Plugin| matches!(it.state, PluginState::Offered | PluginState::Installing);
        let rows = |plugins: Vec<&Plugin>| {
            let rows = plugins.into_iter().map(|it| plugin(it, cx));
            rows.collect::<Vec<Row>>()
        };
        let (offered, here): (Vec<_>, Vec<_>) = state.plugins.iter().partition(is_offered);
        let (built_in, added): (Vec<_>, Vec<_>) = here
            .into_iter()
            .partition(|it| it.state == PluginState::BuiltIn);
        let mut groups: Vec<Group> = problem_of(&state).into_iter().collect();
        if !added.is_empty() {
            groups.push(Group::new("Added", rows(added)));
        }
        if !offered.is_empty() {
            let catalog = Group::new("Catalog", rows(offered));
            groups.push(catalog.note("You see what one asks for before anything of it runs."));
        }
        let view = cx.entity();
        let add = Button::secondary("add-plugin", "Add")
            .with_icon(Icon::Plus)
            .named("Add a plugin from a folder or from git")
            .on_press(move |_, window, cx| add_plugin::open(&view, window, cx));
        let guide = Button::secondary("plugin-guide", "Read the guide")
            .named("Read how to make a plugin")
            .on_press(cx.listener(|this, _, _, cx| this.show_guide(true, cx)));
        groups.push(Group::new(
            "Your own",
            vec![
                row(
                    "From a folder or git",
                    "One that isn't in the catalog.",
                    add,
                ),
                row(
                    "Make one",
                    "Looks, components, effects, checks and tools for agents.",
                    guide,
                ),
            ],
        ));
        if !built_in.is_empty() {
            groups.push(Group::new("Part of Uncut", rows(built_in)));
        }
        groups
    }
}

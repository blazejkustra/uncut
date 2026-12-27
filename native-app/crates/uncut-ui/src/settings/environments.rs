//! The Environments page: this Mac, the servers it knows, and how to add one.

use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::plugins::problem_of;
use super::rows::{Group, Row, row};
use super::{Page, Settings};
use crate::assets::Icon;
use crate::environments::{
    Adding, Environment, EnvironmentOrder, Reach, SshSteps, use_environment, use_this_mac,
};
use crate::parts::{Button, Entry, Item, Popups, TextField, sentence, sheet, words};
use crate::setup::{Secret, SetupOrder, machine, order};
use crate::theme;

const WIDTH: f32 = 480.0;

fn tell(what: EnvironmentOrder, cx: &App) {
    order(SetupOrder::Environment(what), cx);
}

fn in_use() -> AnyElement {
    words("In use", theme::BODY, theme::TEXT_2).into_any_element()
}

fn this_mac(is_in_use: bool) -> Row {
    let control = match is_in_use {
        true => in_use(),
        false => Button::secondary("use-this-mac", "Use")
            .named("Use This Mac")
            .on_press(|_, _, cx| use_this_mac(cx))
            .into_any_element(),
    };
    row("This Mac", "Projects and agents run here.", control)
}

fn about(known: &Environment) -> String {
    let address = &known.address;
    let state = match &known.reach {
        Reach::Unknown => address.clone(),
        Reach::Checking => format!("{address}. Connecting…"),
        Reach::Reachable(who) => format!("{address}. {who}."),
        Reach::Unreachable(why) => format!("{address}. Can't connect: {why}"),
    };
    let warning = known.warning.iter().map(|warning| format!(" {warning}"));
    state + &warning.collect::<String>()
}

fn entries(known: &Environment, page: &Entity<Settings>) -> Vec<Entry> {
    let (id, name, page) = (known.id.clone(), known.name.clone(), page.clone());
    let removed = id.clone();
    vec![
        Item::new("Rename", move |window, cx| {
            page.update(cx, |page, cx| page.rename(&id, &name, window, cx));
        })
        .into(),
        Item::new("Check again", |_, cx| tell(EnvironmentOrder::Check, cx)).into(),
        Entry::Line,
        Item::new("Remove", move |_, cx| {
            tell(EnvironmentOrder::Remove(removed.clone()), cx);
        })
        .into(),
    ]
}

impl Settings {
    pub(super) fn look_at_environments(&self, cx: &App) {
        if self.page == Page::Environments {
            tell(EnvironmentOrder::Check, cx);
        }
    }

    fn rename(&mut self, id: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.to_string()));
        cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            let is_done = matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur);
            let Some((id, _)) = is_done.then(|| this.renamed.take()).flatten() else {
                return;
            };
            let name = input.read(cx).value().to_string();
            tell(EnvironmentOrder::Rename { id, name }, cx);
            cx.notify();
        })
        .detach();
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.renamed = Some((id.to_string(), input));
        cx.notify();
    }

    fn environment(&self, known: &Environment, is_in_use: bool, cx: &Context<Self>) -> Row {
        let id = known.id.clone();
        let renamed = self.renamed.as_ref().filter(|(it, _)| *it == id);
        if let Some((_, input)) = renamed {
            let field = TextField::new("Name of the machine", input);
            return row(known.name.clone(), "", div().w(px(240.0)).child(field));
        }
        let used = id.clone();
        let use_it = match is_in_use {
            true => in_use(),
            false => Button::secondary(SharedString::from(format!("use-{id}")), "Use")
                .named(format!("Use {}", known.name))
                .on_press(move |_, _, cx| use_environment(Some(used.clone()), cx))
                .into_any_element(),
        };
        let (page, about_it) = (cx.entity(), known.clone());
        let more = Button::icon(
            SharedString::from(format!("more-{id}")),
            Icon::More,
            format!("More for {}", known.name),
        )
        .on_press(move |press, window, cx| {
            Popups::menu_under_right(press, entries(&about_it, &page), window, cx);
        });
        let controls = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(use_it)
            .child(more);
        row(known.name.clone(), about(known), controls)
    }

    pub(super) fn environments(&self, cx: &Context<Self>) -> Vec<Group> {
        let state = machine(cx).read(cx).state().clone();
        let environments = &state.environments;
        let now = environments.in_use.as_deref();
        let mut rows = vec![this_mac(now.is_none())];
        rows.extend(environments.known.iter().map(|known| {
            let is_in_use = now == Some(known.id.as_str());
            self.environment(known, is_in_use, cx)
        }));
        let add = Button::secondary("add-machine", "Add…")
            .named("Add a machine")
            .on_press(|_, window, cx| AddMachine::open(window, cx));
        let ssh = Button::secondary("ssh", "Show commands…")
            .named("Show the commands for SSH")
            .on_press(|_, window, cx| OverSsh::open(window, cx));
        let more = vec![
            row(
                "Another machine",
                "A Mac or a Linux machine that runs the Uncut server.",
                add,
            ),
            row(
                "Over SSH",
                "Start a server on a Mac you can sign in to, and reach it safely.",
                ssh,
            ),
        ];
        let known = Group::untitled(rows).note(
            "Projects, footage and agents stay on the machine in use. The picture and the sound \
             play here.",
        );
        let problem = problem_of(&state);
        problem
            .into_iter()
            .chain([known, Group::untitled(more)])
            .collect()
    }
}

fn labelled(name: &'static str, field: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            words(name, theme::BODY, theme::TEXT_2)
                .w(px(72.0))
                .flex_none(),
        )
        .child(div().flex_1().min_w_0().child(field))
}

struct AddMachine {
    address: Entity<InputState>,
    token: Entity<InputState>,
    name: Entity<InputState>,
}

impl AddMachine {
    fn open(window: &mut Window, cx: &mut App) {
        tell(EnvironmentOrder::StopAdding, cx);
        let view = cx.new(|cx| Self::new(window, cx));
        Popups::open_sheet(view.clone().into(), window, cx);
        let field = view.read(cx).address.read(cx).focus_handle(cx);
        window.focus(&field, cx);
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = |hint: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.add(false, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            })
            .detach();
            input
        };
        cx.observe_in(&machine(cx), window, |_, machine, window, cx| {
            let state = machine.read(cx).state().clone();
            if state.environments.adding == Adding::Added {
                window.defer(cx, Popups::close_sheet);
            }
            cx.notify();
        })
        .detach();
        let token = field("The token it printed when it started", window, cx);
        token.update(cx, |token, cx| token.set_masked(true, window, cx));
        Self {
            address: field("studio.local:8790, or the uncut://pair line", window, cx),
            token,
            name: field("How it is called here", window, cx),
        }
    }

    fn add(&self, anyway: bool, cx: &App) {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_string();
        let wanted = EnvironmentOrder::Add {
            name: text(&self.name),
            address: text(&self.address),
            token: Secret(text(&self.token)),
            anyway,
        };
        tell(wanted, cx);
    }
}

impl Render for AddMachine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let adding = machine(cx).read(cx).state().environments.adding.clone();
        let address = self.address.read(cx).value();
        let has_token = address.trim().starts_with("uncut://");
        let token = (!has_token).then(|| labelled("Token", TextField::new("Token", &self.token)));
        let (problem, can_add) = match &adding {
            Adding::Refused { why, can_add } => (Some(why.clone()), *can_add),
            _ => (None, false),
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(sentence(
                "Start the server there with \"uncut-server --host 0.0.0.0\", or the image of \
                 Uncut for Docker. It prints a line with its address and token.",
                theme::SMALL,
                theme::TEXT_2,
            ))
            .child(labelled(
                "Address",
                TextField::new("Address", &self.address),
            ))
            .children(token)
            .child(labelled("Name", TextField::new("Name", &self.name)))
            .children(problem.map(|why| {
                words(why.clone(), theme::SMALL, theme::ERROR)
                    .whitespace_normal()
                    .id("add-problem")
                    .role(Role::Alert)
                    .aria_label(why)
            }));
        let is_checking = adding == Adding::Checking;
        let reason = match () {
            () if is_checking => Some("Looking for the server"),
            () if address.trim().is_empty() => Some("Type the address first"),
            () => None,
        };
        let anyway = can_add.then(|| {
            Button::secondary("add-anyway", "Add anyway")
                .on_press(cx.listener(|this, _, _, cx| this.add(true, cx)))
                .into_any_element()
        });
        let cancel = Button::secondary("cancel", "Cancel")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx))
            .into_any_element();
        let label = if is_checking { "Connecting…" } else { "Add" };
        let add = Button::primary("add", label)
            .named("Add the machine")
            .disabled(reason)
            .on_press(cx.listener(|this, _, _, cx| this.add(false, cx)))
            .into_any_element();
        let buttons = anyway.into_iter().chain([cancel, add]).collect();
        sheet("Add a machine", WIDTH, content, buttons)
    }
}

struct OverSsh {
    host: Entity<InputState>,
}

fn command(id: &'static str, about: &'static str, text: &str) -> impl IntoElement + use<> {
    let shown = SharedString::from(text.to_string());
    let copied = text.to_string();
    let copy = Button::secondary(id, "Copy")
        .named(format!("Copy: {about}"))
        .on_press(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
        });
    let code = words(shown.clone(), theme::SMALL, theme::TEXT)
        .id(shown.clone())
        .role(Role::Label)
        .aria_label(shown)
        .font_family(theme::MONO)
        .whitespace_normal()
        .flex_1()
        .min_w_0()
        .p(px(10.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::LANE);
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(sentence(about, theme::SMALL, theme::TEXT_2))
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(8.0))
                .child(code)
                .child(copy),
        )
}

fn steps(steps: &SshSteps) -> Vec<AnyElement> {
    vec![
        command(
            "copy-start",
            "Run this in a terminal. It starts the server and prints its line.",
            &steps.start,
        )
        .into_any_element(),
        command(
            "copy-tunnel",
            "Run this in a second one, and leave both open.",
            &steps.tunnel,
        )
        .into_any_element(),
        command(
            "copy-address",
            "Then add a machine with this address and the token from the line.",
            &steps.address,
        )
        .into_any_element(),
    ]
}

impl OverSsh {
    fn open(window: &mut Window, cx: &mut App) {
        let view = cx.new(|cx| {
            let host = cx.new(|cx| InputState::new(window, cx).placeholder("you@studio.local"));
            cx.subscribe(&host, |_, host, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let host = host.read(cx).value().to_string();
                    tell(EnvironmentOrder::ShowSsh(host), cx);
                }
            })
            .detach();
            cx.observe(&machine(cx), |_, _, cx| cx.notify()).detach();
            Self { host }
        });
        Popups::open_sheet(view.clone().into(), window, cx);
        let field = view.read(cx).host.read(cx).focus_handle(cx);
        window.focus(&field, cx);
    }
}

impl Render for OverSsh {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_empty = self.host.read(cx).value().trim().is_empty();
        let known = machine(cx).read(cx).state().environments.ssh.clone();
        let below = match known.filter(|_| !is_empty) {
            Some(Ok(known)) => steps(&known),
            Some(Err(why)) => vec![sentence(why, theme::SMALL, theme::ERROR).into_any_element()],
            None => Vec::new(),
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(sentence(
                "Uncut has to be in Applications on that Mac. You run the commands yourself, and \
                 nothing of the server is open to the network.",
                theme::SMALL,
                theme::TEXT_2,
            ))
            .child(labelled("Host", TextField::new("Host", &self.host)))
            .children(below);
        let done = Button::secondary("done", "Done")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx))
            .into_any_element();
        sheet("Reach a Mac over SSH", 560.0, content, vec![done])
    }
}

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Point, Rgba, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    point, px,
};

use super::Chat;
use crate::agent::{Agent, Focus, Order, Status};
use crate::assets::Icon;
use crate::desk::Models;
use crate::menus::ask_name_of_new;
use crate::parts::{Button, Entry, Item, Look as _, Popups, Tip, icon, ring};
use crate::theme;

pub fn dot(colour: Rgba) -> impl IntoElement {
    div().size(px(7.0)).flex_none().rounded_full().bg(colour)
}

fn colour_of(agent: &Agent, place: usize) -> Rgba {
    match agent.status {
        Status::Idle => theme::DISABLED,
        _ => theme::agent(place),
    }
}

fn state_of(agent: &Agent, is_unread: bool) -> &'static str {
    match agent.status {
        Status::Idle if is_unread => "Finished",
        Status::Idle => "",
        Status::Working => "Working",
        Status::Waiting => "Waiting for you",
    }
}

/// One that works has a dot. One that finished has a tick, which opens it.
fn mark_of(place: usize, agent: &Agent, models: &Models, cx: &App) -> Option<AnyElement> {
    if agent.status != Status::Idle {
        return Some(dot(theme::agent(place)).into_any_element());
    }
    if !models.talk.read(cx).is_unread(&agent.id) {
        return None;
    }
    let (talk, id) = (models.talk.clone(), agent.id.clone());
    let name = SharedString::from(format!("{} has finished", agent.name));
    let mark = div()
        .id(("finished-agent", place))
        .role(Role::Button)
        .aria_label(name.clone())
        .tooltip(Tip::view(name, SharedString::default(), None))
        .tooltip_show_delay(theme::TOOLTIP_AFTER)
        .tab_index(0)
        .focus_visible(ring)
        .p(px(4.0))
        .rounded(theme::RADIUS_CONTROL)
        .cursor_pointer()
        .hover(|style| style.bg(theme::HOVER))
        .on_click(move |_, _, cx| talk.update(cx, |talk, cx| talk.show(&id, cx)))
        .child(icon(Icon::Check, 13.0, theme::agent(place)));
    Some(mark.into_any_element())
}

type Give = fn(String) -> Order;

/// Gives an order to the agent that shows.
fn give(models: &Models, order: Give) -> impl Fn(&mut Window, &mut App) + 'static {
    let talk = models.talk.clone();
    move |_, cx| talk.read(cx).order_agent(order)
}

fn agents_menu(models: &Models, at: Point<Pixels>, cx: &App) -> Vec<Entry> {
    let talk = models.talk.read(cx);
    let state = talk.state().clone();
    let shown = talk.agent().map(|agent| agent.id.clone());
    let mut entries: Vec<Entry> = Vec::new();
    for agent in &state.agents {
        let doing = state_of(agent, talk.is_unread(&agent.id));
        let (talk, id) = (models.talk.clone(), agent.id.clone());
        let item = Item::new(agent.name.clone(), move |_, cx| {
            talk.update(cx, |talk, cx| talk.show(&id, cx));
        });
        let is_shown = Some(&agent.id) == shown.as_ref();
        entries.push(item.key(doing).checked(is_shown).into());
    }
    let is_alone = state.agents.len() < 2;
    entries.push(Entry::Line);
    let new = Focus::ALL.map(|focus| {
        let talk = models.talk.clone();
        let item = Item::new(focus.name(), move |window, cx| {
            let talk = talk.clone();
            let add = move |name: &str, _: &mut Window, cx: &mut App| {
                let name = (!name.is_empty()).then(|| name.to_string());
                talk.update(cx, |talk, _| talk.order_new_agent(name, focus));
            };
            ask_name_of_new("Name of the agent", focus.name(), at, add, window, cx);
        });
        Entry::from(item.key(focus.meaning()))
    });
    let new = Item::more("New agent", new.into());
    entries.push(new.icon(Icon::Plus).into());
    let removal = Item::new(
        "Remove this agent",
        give(models, |agent| Order::RemoveAgent { agent }),
    );
    entries.push(
        removal
            .icon(Icon::Trash)
            .disabled(is_alone.then_some("A project keeps one agent"))
            .into(),
    );
    entries
}

fn more_menu(models: &Models, cx: &App) -> Vec<Entry> {
    let talk = models.talk.read(cx);
    let mut entries: Vec<Entry> = Vec::new();
    if let Some(agent) = talk.agent() {
        let shown = &agent.chat;
        for chat in agent.chats.iter().rev() {
            let (talk, agent, id) = (models.talk.clone(), agent.id.clone(), chat.id.clone());
            let item = Item::new(chat.title.clone(), move |_, cx| {
                let (agent, chat) = (agent.clone(), id.clone());
                talk.read(cx).order(Order::ShowChat { agent, chat });
            });
            entries.push(
                item.key(chat.when.clone())
                    .checked(chat.id == *shown)
                    .into(),
            );
        }
        if !entries.is_empty() {
            entries.push(Entry::Line);
        }
    }
    let is_idle = !talk.is_working();
    let compact = Item::new(
        "Compact this chat",
        give(models, |agent| Order::Compact { agent }),
    );
    let nothing = talk.turns().is_empty().then_some("Nothing was said yet");
    let busy = (!is_idle).then_some("The agent is working");
    entries.push(compact.disabled(nothing.or(busy)).into());
    let follows = talk.follows;
    let follow = models.talk.clone();
    let follow = Item::new("Follow agent", move |_, cx| {
        follow.update(cx, |talk, cx| talk.follow(!follows, cx));
    });
    entries.push(follow.checked(follows).into());
    let agents = &talk.state().agents;
    let all_idle = agents.iter().all(|agent| agent.status == Status::Idle);
    entries.push(
        Item::new("Stop all agents", give(models, |_| Order::StopAll))
            .disabled(all_idle.then_some("No agent is working"))
            .into(),
    );
    entries
}

impl Chat {
    pub(super) fn head(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let talk = self.models.talk.read(cx);
        let place = talk.place();
        let agent = talk.agent().cloned().unwrap_or_default();
        let others = talk.state().agents.iter().enumerate();
        let others = others.filter(|(index, _)| *index != place);
        let others: Vec<_> = others
            .filter_map(|(index, it)| mark_of(index, it, &self.models, cx))
            .collect();
        let has_plan = talk.state().plan.is_some();
        let models = self.models.clone();
        let agents = Button::quiet("agent", SharedString::from(agent.name.clone()))
            .named(format!("Agent, {}", agent.name))
            .chevron()
            .on_press({
                let models = models.clone();
                move |press, window, cx| {
                    let under = press.bounds.bottom_left() + point(px(0.0), px(4.0));
                    let entries = agents_menu(&models, under, cx);
                    Popups::menu_under(press, entries, window, cx);
                }
            });
        let plan = Button::quiet("plan", "Plan")
            .size(theme::SMALL)
            .colour(theme::TEXT_2)
            .selected(self.models.desk.read(cx).shows_plan)
            .disabled((!has_plan).then_some("The agent writes one before a new film"))
            .on_press({
                let desk = models.desk.clone();
                move |_, _, cx| desk.update(cx, |desk, cx| desk.toggle_plan(cx))
            });
        let start = Button::icon("new-chat", Icon::Compose, "New chat")
            .disabled(self.turns.is_empty().then_some("This chat is new"))
            .on_press({
                let new_chat = give(&models, |agent| Order::NewChat { agent });
                move |_, window, cx| new_chat(window, cx)
            });
        let more =
            Button::icon("chat-more", Icon::More, "More").on_press(move |press, window, cx| {
                Popups::menu_under_right(press, more_menu(&models, cx), window, cx);
            });
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(theme::HEAD))
            .pl(px(17.0))
            .pr(px(8.0))
            .child(dot(colour_of(&agent, place)))
            .child(agents)
            .child(div().flex().items_center().gap(px(4.0)).children(others))
            .child(div().flex_1())
            .child(plan)
            .child(start)
            .child(more)
            .type_size(theme::BODY)
    }
}

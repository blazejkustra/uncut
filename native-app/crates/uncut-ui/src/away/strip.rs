//! A line across the window about the connection and the files on their way.

use gpui::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::moves::{Move, Way};
use super::{Away, Line, of};
use crate::assets::Icon;
use crate::environments::{use_environment, use_this_mac};
use crate::number;
use crate::parts::{Button, Entry, Item, Look as _, Popups, Tip, icon, words};
use crate::preferences::preferences;
use crate::settings::{Page, open_settings};
use crate::setup::machine;
use crate::theme;

fn line_of(sentence: String, id: &'static str) -> gpui::Stateful<gpui::Div> {
    let sentence = SharedString::from(sentence);
    let text = words(sentence.clone(), theme::SMALL, theme::TEXT)
        .figures()
        .truncate();
    div()
        .id(id)
        .role(Role::Status)
        .aria_label(sentence)
        .flex_none()
        .h(px(32.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .bg(theme::PANEL)
        .border_b_1()
        .border_color(theme::HAIRLINE)
        .child(text)
}

fn trouble(away: &Away) -> Option<AnyElement> {
    let name = &away.name;
    let (sentence, why) = match &away.line {
        Line::Connected => return None,
        Line::Connecting => (format!("Connecting to {name}…"), String::new()),
        Line::Lost(why) if away.was_connected => (
            format!("Reconnecting to {name}… Changes are paused."),
            why.clone(),
        ),
        Line::Lost(why) => (format!("Can't connect to {name}. {why}"), String::new()),
    };
    let mark = icon(Icon::Machines, 14.0, theme::WARNING);
    let back = Button::quiet("back-to-this-mac", "Work on this Mac")
        .size(theme::SMALL)
        .height(theme::DENSE)
        .on_press(|_, _, cx| use_this_mac(cx));
    let line = line_of(sentence, "connection");
    let line = match why.is_empty() {
        true => line,
        false => line
            .tooltip(Tip::view(why.into(), SharedString::default(), None))
            .tooltip_show_delay(theme::TOOLTIP_AFTER),
    };
    let line = line.child(div().flex_1()).child(back);
    Some(
        div()
            .relative()
            .child(line.pl(px(34.0)))
            .child(mark_at(mark))
            .into_any_element(),
    )
}

fn mark_at(mark: impl IntoElement) -> impl IntoElement {
    div().absolute().left(px(12.0)).top(px(9.0)).child(mark)
}

fn moving(it: &Move, more: usize, away: &Entity<Away>, name: &str) -> AnyElement {
    let part = number::percent(it.part);
    let file = &it.name;
    let sentence = match it.way {
        Way::There => format!("Uploading {file} to {name}, {part}"),
        Way::Here => format!("Downloading {file} from {name}, {part}"),
    };
    let sentence = match more {
        0 => sentence,
        more => format!("{sentence}, and {more} more"),
    };
    let (away, id) = (away.clone(), it.id);
    let stop = Button::quiet("stop-moving", "Stop")
        .size(theme::SMALL)
        .height(theme::DENSE)
        .on_press(move |_, _, cx| away.read(cx).cancel(id));
    line_of(sentence, "moving").child(stop).into_any_element()
}

/// Nothing while all is well.
pub fn strip(away: &Entity<Away>, cx: &App) -> Vec<AnyElement> {
    let now = away.read(cx);
    let moves = now.moves();
    let first = moves.first();
    let moving = first.map(|it| moving(it, moves.len() - 1, away, &now.name));
    trouble(now).into_iter().chain(moving).collect()
}

/// Says where the window works, and changes it. Nothing for someone who works on this Mac alone.
pub fn switcher(window: &Window, cx: &App) -> Option<Button> {
    let away = of(window, cx);
    if away.is_none() && !preferences(cx).shows_environments {
        return None;
    }
    let name = match &away {
        Some(away) => away.read(cx).name.clone(),
        None => "This Mac".to_string(),
    };
    let button = Button::quiet("environment", name.clone())
        .named(format!("Environment, {name}"))
        .with_icon(Icon::Machines)
        .icon_colour(theme::TEXT_2)
        .colour(theme::TEXT_2)
        .chevron();
    Some(button.on_press(|press, window, cx| {
        let entries = environments(cx);
        Popups::menu_under(press, entries, window, cx);
    }))
}

fn environments(cx: &App) -> Vec<Entry> {
    let state = machine(cx).read(cx).state().clone();
    let state = &state.environments;
    let item = |id: Option<String>, name: String| -> Entry {
        let is_in_use = state.in_use == id;
        let pressed = move |_: &mut Window, cx: &mut App| use_environment(id.clone(), cx);
        Item::new(name, pressed).checked(is_in_use).into()
    };
    let known = state.known.iter();
    let known = known.map(|known| item(Some(known.id.clone()), known.name.clone()));
    let mut entries = vec![item(None, "This Mac".to_string())];
    entries.extend(known);
    entries.push(Entry::Line);
    let page = Item::new("Environments…", |_, cx| {
        open_settings(Page::Environments, cx)
    });
    entries.push(page.into());
    entries
}

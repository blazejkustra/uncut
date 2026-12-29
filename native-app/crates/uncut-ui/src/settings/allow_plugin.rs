//! What a plugin asks for, whole, before anything of it runs. The yes is for what stands here and
//! for nothing else.

use gpui::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use crate::assets::Icon;
use crate::parts::{Button, Look as _, Notice, Popups, Scrollbar, bottom_fade, icon, sheet, words};
use crate::setup::{Plugin, PluginState, SetupOrder, Terms, machine, order};
use crate::theme;

const WIDTH: f32 = 520.0;
const MOST: f32 = 330.0;
const NAMES: f32 = 92.0;

struct AllowPlugin {
    /// As it was when the sheet opened. The buttons speak about this alone.
    shown: Plugin,
    /// The yes is given and the service hasn't answered yet.
    is_asked: bool,
    was_refused: bool,
    scroll: ScrollHandle,
}

pub fn open(id: &str, window: &mut Window, cx: &mut App) {
    let state = machine(cx).read(cx).state().clone();
    let Some(plugin) = state.plugins.iter().find(|it| it.id == id) else {
        return;
    };
    let shown = plugin.clone();
    let view = cx.new(|cx| {
        let machine = machine(cx);
        cx.observe_in(&machine, window, |this: &mut AllowPlugin, _, window, cx| {
            this.hear(window, cx);
        })
        .detach();
        AllowPlugin {
            shown,
            is_asked: false,
            was_refused: false,
            scroll: ScrollHandle::new(),
        }
    });
    Popups::open_sheet(view.into(), window, cx);
}

fn list(items: &[String]) -> String {
    items.join(", ")
}

/// An argument with spaces or nothing in it stands in quotes, so that one can't look like two.
fn quoted(argument: &str) -> String {
    let is_plain = |letter: char| letter.is_alphanumeric() || "-_./:=@+,%".contains(letter);
    match !argument.is_empty() && argument.chars().all(is_plain) {
        true => argument.to_string(),
        false => format!("{argument:?}"),
    }
}

/// Each argument on a line of its own.
pub fn command_lines(command: &[String]) -> Vec<String> {
    command.iter().map(|part| quoted(part)).collect()
}

fn fact(name: &'static str, value: impl IntoElement, spoken: String) -> AnyElement {
    div()
        .id(name)
        .role(Role::ListItem)
        .aria_label(format!("{name}: {spoken}"))
        .flex()
        .gap(px(12.0))
        .child(
            words(name, theme::SMALL, theme::TEXT_3)
                .w(px(NAMES))
                .flex_none(),
        )
        .child(div().flex_1().min_w_0().child(value))
        .into_any_element()
}

fn text_fact(name: &'static str, value: &str) -> Option<AnyElement> {
    let shown = words(value.to_string(), theme::SMALL, theme::TEXT_2).whitespace_normal();
    (!value.is_empty()).then(|| fact(name, shown, value.to_string()))
}

fn runs(command: &[String]) -> AnyElement {
    if command.is_empty() {
        let text = "No program of its own";
        return fact(
            "Runs",
            words(text, theme::SMALL, theme::TEXT_2),
            text.to_string(),
        );
    }
    let lines = command_lines(command);
    let spoken = lines.join(" ");
    let lines = lines.into_iter().enumerate().map(|(index, line)| {
        words(line, theme::SMALL, theme::TEXT)
            .whitespace_normal()
            .pl(px(if index == 0 { 0.0 } else { 14.0 }))
    });
    let block = div()
        .code()
        .px(px(10.0))
        .py(px(7.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::LANE)
        .children(lines);
    fact("Runs", block, spoken)
}

fn asks(terms: &Terms) -> Vec<AnyElement> {
    let nothing = ["It asks for nothing.".to_string()];
    let asks = match terms.asks.is_empty() {
        true => &nothing[..],
        false => &terms.asks[..],
    };
    let dot = || {
        let dot = div().size(px(4.0)).rounded_full().bg(theme::TEXT_3);
        div().p(px(5.0)).child(dot).into_any_element()
    };
    let line = |text: &String, mark: AnyElement| {
        div()
            .id(SharedString::from(text.clone()))
            .role(Role::ListItem)
            .aria_label(text.clone())
            .flex()
            .gap(px(8.0))
            .child(div().pt(px(2.0)).child(mark))
            .child(
                words(text.clone(), theme::BODY, theme::TEXT)
                    .whitespace_normal()
                    .flex_1()
                    .min_w_0(),
            )
            .into_any_element()
    };
    let asked = asks.iter().map(|it| line(it, dot()));
    let warned = terms.warnings.iter().map(|it| {
        line(
            it,
            icon(Icon::Warning, 14.0, theme::WARNING).into_any_element(),
        )
    });
    asked.chain(warned).collect()
}

impl AllowPlugin {
    fn now(&self, cx: &App) -> Option<Plugin> {
        let state = machine(cx).read(cx).state().clone();
        let mut plugins = state.plugins.iter();
        plugins.find(|it| it.id == self.shown.id).cloned()
    }

    /// The plugin on the disk isn't the one that stands here any more.
    fn has_changed(&self, cx: &App) -> bool {
        self.now(cx).is_none_or(|now| now.terms != self.shown.terms)
    }

    fn problem(&self, cx: &App) -> Option<String> {
        let state = machine(cx).read(cx).state().clone();
        let problem = state.problem.as_ref().filter(|_| self.was_refused);
        problem.map(|it| it.text.clone())
    }

    /// The sheet stays until the plugin is on, so that a refusal shows where the yes was given.
    fn hear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_asked {
            let is_on = self.now(cx).is_some_and(|now| now.state == PluginState::On);
            if is_on {
                window.defer(cx, Popups::close_sheet);
            } else if machine(cx).read(cx).state().problem.is_some() {
                self.is_asked = false;
                self.was_refused = true;
            }
        }
        cx.notify();
    }

    fn allow(&mut self, cx: &mut Context<Self>) {
        self.is_asked = true;
        self.was_refused = false;
        let allowed = SetupOrder::AllowPlugin {
            id: self.shown.id.clone(),
            terms: Box::new(self.shown.terms.clone()),
        };
        order(allowed, cx);
        cx.notify();
    }

    fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.now(cx) {
            Some(now) => {
                self.shown = now;
                self.was_refused = false;
                self.scroll = ScrollHandle::new();
                cx.notify();
            }
            None => window.defer(cx, Popups::close_sheet),
        }
    }

    fn facts(&self) -> impl IntoElement + use<> {
        let terms = &self.shown.terms;
        let adds = terms.adds.iter();
        let adds = adds.map(|(kind, names)| text_fact(kind.title(), &list(names)));
        let runs = [
            Some(runs(&terms.command)),
            text_fact("May", &list(&terms.capabilities)),
        ];
        let made = [
            text_fact("Version", &self.shown.version),
            text_fact("By", &self.shown.author),
            text_fact("From", terms.from.as_deref().unwrap_or_default()),
            text_fact("Folder", &terms.folder),
            text_fact("Name", &self.shown.id),
        ];
        div()
            .id("facts")
            .role(Role::List)
            .aria_label("What the plugin is")
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(runs.into_iter().chain(adds).chain(made).flatten())
    }

    fn changed_line(cx: &Context<Self>) -> AnyElement {
        let text = "It changed while this was open. Read what it asks for now.";
        let again = Button::secondary("read-again", "Show it")
            .size(theme::SMALL)
            .on_press(cx.listener(|this, _, window, cx| this.read_again(window, cx)));
        let notice = Notice::new("plugin-changed", text).help(again).beside();
        notice.into_any_element()
    }
}

impl Render for AllowPlugin {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_changed = self.has_changed(cx);
        let problem = self.problem(cx).filter(|_| !has_changed);
        let why_not = match (has_changed, self.is_asked) {
            (true, _) => Some("It changed. Read it again first"),
            (false, true) => Some("Turning it on"),
            (false, false) => None,
        };
        let body = div()
            .id("terms")
            .max_h(px(MOST))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(asks(&self.shown.terms)),
            )
            .child(self.facts());
        let body = div()
            .relative()
            .child(body)
            .child(bottom_fade(&self.scroll, theme::SHEET))
            .child(Scrollbar::new("terms-scrollbar", &self.scroll));
        let content = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .children(has_changed.then(|| Self::changed_line(cx)))
            .children(problem.map(|it| Notice::new("plugin-refused", it)))
            .child(body);
        let not_now = Button::secondary("not-now", "Not now")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        let allow = Button::primary("allow-plugin", "Allow")
            .disabled(why_not)
            .on_press(cx.listener(|this, _, _, cx| this.allow(cx)));
        let title = format!("Allow {}?", self.shown.name);
        let buttons = vec![not_now.into_any_element(), allow.into_any_element()];
        sheet(title, WIDTH, content, buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_argument_cannot_look_like_two_or_like_none() {
        let command = ["node", "run it.js", "", "--key=a"].map(str::to_string);
        assert_eq!(
            command_lines(&command),
            ["node", "\"run it.js\"", "\"\"", "--key=a"]
        );
    }

    #[test]
    fn hidden_letters_of_an_argument_show() {
        let command = ["sh\u{202e}".to_string(), "a\nb".to_string()];
        assert_eq!(command_lines(&command), ["\"sh\\u{202e}\"", "\"a\\nb\""]);
    }
}

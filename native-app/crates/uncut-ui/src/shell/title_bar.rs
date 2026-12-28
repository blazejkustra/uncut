//! The bar at the top of an open project.

use gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_model::UpdateProject;

use super::menus;
use crate::assets::Icon;
use crate::away;
use crate::desk::Models;
use crate::exports::short_words;
use crate::layout::{Panel, TITLE_BAR, ViewKind};
use crate::parts::{Button, Entry, Item, Popups, Segments, TextField, Tip, go_home, words};
use crate::theme;

/// The room the window's own three buttons take.
const TRAFFIC_LIGHTS: f32 = 76.0;
const EXPORT_WIDTH: f32 = 72.0;
/// Below this the names of files have no room here.
const NARROW: f32 = 1200.0;
const WIDEST_TOLD: f32 = 270.0;
const LONGEST_NAME: usize = 100;

pub struct TitleBar {
    models: Models,
    renaming: Option<Entity<InputState>>,
}

impl TitleBar {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.exports, |_, _, cx| cx.notify()).detach();
        let toasts = models.popups.read(cx).toasts.clone();
        cx.observe(&toasts, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            renaming: None,
        }
    }

    pub fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.models.session.read(cx).name();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            let is_done = matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur);
            if !is_done || this.renaming.take().is_none() {
                return;
            }
            cx.notify();
            let name = input.read(cx).value();
            let name: String = name.trim().chars().take(LONGEST_NAME).collect();
            this.set_name(name, window, cx);
            if matches!(event, InputEvent::PressEnter { .. }) {
                go_home(window, cx);
            }
        })
        .detach();
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.renaming = Some(input);
        cx.notify();
    }

    fn set_name(&self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.models.session.update(cx, |session, cx| {
            if name.is_empty() || session.name() == name {
                return;
            }
            let set = [("name".to_string(), name.into())].into_iter().collect();
            let op = UpdateProject::new(set);
            session.send(vec![op.into()], "Rename the project".into(), window, cx);
        });
    }

    fn project(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(input) = &self.renaming {
            return div()
                .w(px(240.0))
                .child(TextField::new("Project name", input))
                .into_any_element();
        }
        let this = cx.entity();
        let models = self.models.clone();
        Button::quiet("project", self.models.session.read(cx).name())
            .named("Project")
            .chevron()
            .on_press(move |press, window, cx| {
                let this = this.clone();
                let rename = Item::new("Rename", move |window, cx| {
                    this.update(cx, |this, cx| this.rename(window, cx));
                });
                let mut entries: Vec<Entry> = vec![rename.into()];
                entries.extend(menus::project_entries(&models, cx));
                Popups::menu_under(press, entries, window, cx);
            })
            .into_any_element()
    }

    /// Says nothing as long as every change is on the disk.
    fn trouble(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let trouble = self.models.session.read(cx).trouble()?;
        let text = words("Not saved.", theme::SMALL, theme::WARNING)
            .id("not-saved")
            .role(Role::Alert)
            .aria_label(format!("Not saved. {}", trouble.why))
            .tooltip(Tip::view(trouble.why, SharedString::default(), None))
            .tooltip_show_delay(theme::TOOLTIP_AFTER);
        let session = self.models.session.clone();
        let help = match trouble.can_retry {
            true => Button::quiet("retry-save", "Retry")
                .named("Try to save again")
                .on_press(move |_, window, cx| {
                    session.update(cx, |session, cx| session.retry(window, cx));
                }),
            false => Button::quiet("mend", "See why")
                .named("See what is wrong with the project file")
                .on_press(move |_, window, cx| {
                    session.update(cx, |session, cx| session.mend(window, cx));
                }),
        };
        let line = div().flex().items_center().pl(px(8.0)).gap(px(2.0));
        Some(line.child(text).child(help).into_any_element())
    }

    fn panel(&self, panel: Panel, window: &Window, cx: &Context<Self>) -> Button {
        let is_open = self.models.desk.read(cx).is_open(panel, window);
        let (icon, name, key) = match panel {
            Panel::Library if is_open => (Icon::LibraryOpen, "Library", "⇧⌘L"),
            Panel::Library => (Icon::Library, "Library", "⇧⌘L"),
            Panel::Inspector => (Icon::Inspector, "Inspector", "⇧⌘I"),
            Panel::Chat => (Icon::Chat, "Chat", "⌥⌘L"),
        };
        let models = self.models.clone();
        Button::icon(name, icon, name)
            .key(key)
            .colour(theme::TEXT_3)
            .selected(is_open)
            .without_fill()
            .on_press(move |_, window, cx| {
                let still = models.is_still(cx);
                models
                    .desk
                    .update(cx, |desk, cx| desk.toggle(panel, still, window, cx));
            })
    }

    fn views(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let models = self.models.clone();
        let current = self.models.desk.read(cx).view();
        let chosen = ViewKind::ALL.iter().position(|view| *view == current);
        let keys = ["⌥⌘1", "⌥⌘2", "⌥⌘3"];
        let choices = ViewKind::ALL.iter().zip(keys);
        let choices = choices.map(|(view, key)| (view.name().into(), key.into()));
        Segments::new(
            "views",
            "View",
            choices,
            chosen.unwrap_or(0),
            move |index, window, cx| {
                let still = models.is_still(cx);
                models.desk.update(cx, |desk, cx| {
                    desk.show(ViewKind::ALL[index], still, window, cx);
                });
            },
        )
    }

    fn history(&self, cx: &Context<Self>) -> [Button; 2] {
        let session = self.models.session.read(cx);
        let (undo, redo) = (self.models.session.clone(), self.models.session.clone());
        [
            Button::icon("undo", Icon::Undo, "Undo")
                .key("⌘Z")
                .disabled(session.undo_reason())
                .on_press(move |_, window, cx| {
                    undo.update(cx, |session, cx| session.undo(window, cx));
                }),
            Button::icon("redo", Icon::Redo, "Redo")
                .key("⇧⌘Z")
                .disabled(session.redo_reason())
                .on_press(move |_, window, cx| {
                    redo.update(cx, |session, cx| session.redo(window, cx));
                }),
        ]
    }
}

/// Moves the window, as the title bar of every Mac app does.
pub fn drag_area() -> gpui::Stateful<gpui::Div> {
    div()
        .id("drag-area")
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            match event.click_count {
                2 => window.titlebar_double_click(),
                _ => window.start_window_move(),
            }
        })
}

impl Render for TitleBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let models = self.models.clone();
        let [undo, redo] = self.history(cx);
        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(self.panel(Panel::Library, window, cx))
            .child(self.project(cx))
            .children(away::of(window, cx).and_then(|_| away::switcher(window, cx)))
            .children(self.trouble(cx));
        let waits = self.models.talk.read(cx).is_any_waiting().then(|| {
            div()
                .id("waits")
                .role(Role::Status)
                .aria_label("An agent is waiting for you")
                .absolute()
                .top(px(4.0))
                .right(px(3.0))
                .size(px(7.0))
                .rounded_full()
                .bg(theme::AGENT)
        });
        let exporting = self.models.exports.read(cx).current(cx).map(short_words);
        let export_name = match &exporting {
            Some(state) => format!("Export, {state}"),
            None => "Export".to_string(),
        };
        let export_words = exporting.unwrap_or("Export".into());
        let toasts = models.popups.read(cx).toasts.clone();
        let is_narrow = window.viewport_size().width < px(NARROW);
        let told = toasts.update(cx, |toasts, cx| toasts.in_title_bar(is_narrow, cx));
        let right = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(2.0))
            .children(told.map(|told| div().flex_none().max_w(px(WIDEST_TOLD)).child(told)))
            .child(undo)
            .child(redo)
            .child(div().w(px(12.0)))
            .child(self.panel(Panel::Inspector, window, cx))
            .child(
                div()
                    .relative()
                    .child(self.panel(Panel::Chat, window, cx))
                    .children(waits),
            )
            .child(div().w(px(10.0)))
            .child(
                Button::primary("export", export_words)
                    .named(export_name)
                    .least_width(EXPORT_WIDTH)
                    .key("⌘E")
                    .on_press(move |_, window, cx| super::export::open(&models, window, cx)),
            );
        drag_area()
            .role(Role::Banner)
            .aria_label("Title bar")
            .size_full()
            .h(px(TITLE_BAR))
            .flex()
            .items_center()
            .bg(theme::STAGE)
            .pr(px(12.0))
            .child(left.pl(px(TRAFFIC_LIGHTS)))
            .child(self.views(cx))
            .child(right.pl(px(TRAFFIC_LIGHTS - 12.0)))
    }
}

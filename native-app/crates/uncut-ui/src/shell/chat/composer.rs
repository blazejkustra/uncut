//! The composer: words, what they point at, and how the agent works on them.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, ClipboardEntry, Context, Entity, ExternalPaths,
    Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _, PathBuilder,
    PathPromptOptions, Pixels, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, canvas, div, point, px,
};
use gpui_kit::component::input::{
    Backspace, DeleteToBeginningOfLine, Enter, Escape, InputEvent, MoveDown, MoveUp, Textarea,
    TextareaState,
};

use super::suggest::{self, detail_of, item_chip, moment_chip, query};
use super::thread::chip;
use crate::agent::{Access, Chip, ChipKind, Context as Fill, Effort, Order, Provider};
use crate::assets::Icon;
use crate::desk::Models;
use crate::parts::{Button, Entry, Item, Look as _, Popups, Press, Tip, go_home, icon, words};
use crate::theme;

/// The ring shows from here on.
const HALF: f64 = 0.5;
const NOTICE: &str = "Not made by or affiliated with Anthropic or OpenAI.";

pub struct Composer {
    models: Models,
    draft: Entity<TextareaState>,
    sent: Vec<String>,
    /// Which of the sent messages shows, from the newest.
    recalled: Option<usize>,
    found: Vec<(Chip, String)>,
    lit: usize,
}

impl Composer {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 10)
                .submit_on_enter(true)
                .placeholder("Ask for an edit")
        });
        cx.subscribe_in(&draft, window, |this, _, event, window, cx| match event {
            InputEvent::Change => {
                this.find(cx);
                cx.notify();
            }
            InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
            InputEvent::Focus | InputEvent::Blur => cx.notify(),
            InputEvent::PressEnter { .. } => {}
        })
        .detach();
        cx.observe(&models.talk, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            draft,
            sent: Vec::new(),
            recalled: None,
            found: Vec::new(),
            lit: 0,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.draft.update(cx, |draft, cx| draft.focus(window, cx));
    }

    fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.write(text.to_string(), text.len(), window, cx);
        self.found.clear();
        cx.notify();
    }

    fn write(&self, text: String, cursor: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.update(cx, |draft, cx| {
            draft.set_value(text, window, cx);
            draft.set_selected_range(cursor..cursor, cx);
        });
    }

    /// Starts a message for you to finish, unless one is being written.
    pub fn start(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.read(cx).value().trim().is_empty() {
            self.set_text(text, window, cx);
        }
        self.focus(window, cx);
    }

    /// A waiting message comes back in front of what is written.
    pub fn take_back(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.draft.read(cx).value();
        let text = match now.trim() {
            "" => text.to_string(),
            now => format!("{text}\n{now}"),
        };
        self.set_text(&text, window, cx);
        self.focus(window, cx);
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.found.is_empty() {
            self.pick(self.lit, window, cx);
            return;
        }
        let text = self.draft.read(cx).value().to_string();
        let sent = self.models.talk.update(cx, |talk, cx| talk.send(&text, cx));
        if sent {
            if !text.trim().is_empty() {
                self.sent.push(text.trim().to_string());
            }
            self.recalled = None;
            self.set_text("", window, cx);
        }
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        self.lit = 0;
        let draft = self.draft.read(cx);
        let (text, cursor) = (draft.value(), draft.cursor());
        let fps = self.models.transport.read(cx).fps();
        self.found = match query(&text, cursor) {
            Some(asked) if asked.sign == '@' => {
                let board = self.models.session.read(cx).kept_board();
                let found = board.map(|board| suggest::points(&board, fps, asked.text));
                let found = found.unwrap_or_default().into_iter();
                found
                    .map(|it| (detail_of(&it, fps), it))
                    .map(|(a, b)| (b, a))
                    .collect()
            }
            Some(asked) => suggest::skills(&self.models.talk.read(cx).state().skills, asked.text),
            None => Vec::new(),
        };
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((chip, _)) = self.found.get(index).cloned() else {
            return;
        };
        let draft = self.draft.read(cx);
        let (text, cursor) = (draft.value(), draft.cursor());
        if let Some(asked) = query(&text, cursor) {
            let rest = format!("{}{}", &text[..asked.at], text[cursor..].trim_start());
            let at = asked.at;
            self.write(rest, at, window, cx);
        }
        self.found.clear();
        self.add(chip, cx);
    }

    pub fn add(&mut self, chip: Chip, cx: &mut Context<Self>) {
        self.models
            .talk
            .update(cx, |talk, cx| talk.add_chip(chip, cx));
    }

    pub fn add_files(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        for path in paths.paths() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let file = Chip {
                kind: ChipKind::File(path.to_string_lossy().into_owned()),
                label: name.into_owned(),
                frame: None,
                picture: None,
            };
            self.add(file, cx);
        }
    }

    /// The selected items, or the moment under the playhead.
    pub fn add_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.models.session.read(cx);
        let transport = self.models.transport.read(cx);
        let (frame, fps) = (transport.frame(), transport.fps());
        let selected = session.selected.first().and_then(|id| {
            let board = session.kept_board()?;
            Some(item_chip(board.clip(id)?, fps))
        });
        self.add(selected.unwrap_or_else(|| moment_chip(frame)), cx);
        self.focus(window, cx);
    }

    fn step(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.found.is_empty() {
            let count = self.found.len();
            self.lit = match down {
                true => (self.lit + 1) % count,
                false => (self.lit + count - 1) % count,
            };
            cx.notify();
            return true;
        }
        self.recall(down, window, cx)
    }

    /// Walks the messages sent before.
    fn recall(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_empty = self.draft.read(cx).value().is_empty();
        let next = match (self.recalled, down) {
            (None, false) if is_empty && !self.sent.is_empty() => Some(0),
            (Some(at), false) => Some((at + 1).min(self.sent.len() - 1)),
            (Some(at), true) => at.checked_sub(1),
            _ => return false,
        };
        let text = next.map(|at| self.sent[self.sent.len() - 1 - at].clone());
        self.set_text(&text.unwrap_or_default(), window, cx);
        self.recalled = next;
        true
    }

    fn with_keys(&self, field: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        field
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.step(false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if this.step(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                match this.found.is_empty() {
                    true => go_home(window, cx),
                    false => {
                        this.found.clear();
                        cx.notify();
                    }
                }
            }))
            .capture_action(cx.listener(|this, _: &Backspace, _, cx| {
                if this.draft.read(cx).value().is_empty() {
                    let talk = this.models.talk.clone();
                    talk.update(cx, |talk, cx| {
                        let last = talk.chips.len().wrapping_sub(1);
                        talk.remove_chip(last, cx);
                    });
                }
            }))
            .capture_action(cx.listener(|this, enter: &Enter, _, cx| {
                let is_empty = this.draft.read(cx).value().trim().is_empty();
                if enter.secondary && is_empty && this.answers(true, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &DeleteToBeginningOfLine, _, cx| {
                let is_empty = this.draft.read(cx).value().is_empty();
                if is_empty && this.answers(false, cx) {
                    cx.stop_propagation();
                }
            }))
    }

    /// With nothing written, the keys of the request above work here too.
    fn answers(&self, is_yes: bool, cx: &mut Context<Self>) -> bool {
        let waits = self
            .models
            .talk
            .read(cx)
            .agent()
            .is_some_and(|agent| !agent.requests.is_empty());
        if waits {
            cx.emit(Answered { is_yes });
        }
        waits
    }

    fn suggestions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.found.is_empty() {
            return None;
        }
        let rows: Vec<_> = self
            .found
            .iter()
            .enumerate()
            .map(|(index, (found, detail))| {
                let picture = found.picture.as_ref().and_then(|(media, at)| {
                    let pictures = self.models.pictures.clone();
                    pictures.update(cx, |pictures, cx| pictures.frame(media, *at, 40, cx))
                });
                let mark = match picture {
                    Some(picture) => crate::parts::thumbnail(picture, 32.0, 18.0),
                    None => div()
                        .w(px(32.0))
                        .flex()
                        .justify_center()
                        .child(icon(
                            super::thread::chip_icon(&found.kind),
                            14.0,
                            theme::TEXT_2,
                        ))
                        .into_any_element(),
                };
                div()
                    .id(("found", index))
                    .role(Role::ListBoxOption)
                    .aria_label(found.label.clone())
                    .aria_selected(index == self.lit)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(28.0))
                    .px(px(6.0))
                    .rounded(theme::RADIUS_CONTROL)
                    .cursor_pointer()
                    .when(index == self.lit, |it| it.bg(theme::ACTIVE))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if *over && this.lit != index {
                            this.lit = index;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick(index, window, cx);
                        this.focus(window, cx);
                    }))
                    .child(mark)
                    .child(
                        words(found.label.clone(), theme::BODY, theme::TEXT)
                            .flex_shrink_0()
                            .max_w(px(200.0))
                            .truncate(),
                    )
                    .child(
                        words(detail.clone(), theme::SMALL, theme::TEXT_3)
                            .figures()
                            .min_w_0()
                            .truncate(),
                    )
            })
            .collect();
        let list = div()
            .id("suggestions")
            .role(Role::ListBox)
            .aria_label("Suggestions")
            .absolute()
            .bottom_full()
            .left(px(12.0))
            .right(px(12.0))
            .mb(px(4.0))
            .occlude()
            .popover()
            .rounded(theme::RADIUS_BLOCK)
            .p(px(5.0))
            .children(rows);
        Some(gpui::deferred(list).into_any_element())
    }

    fn chips(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chips = self.models.talk.read(cx).chips.clone();
        if chips.is_empty() {
            return None;
        }
        let row: Vec<_> = chips
            .iter()
            .enumerate()
            .map(|(index, it)| {
                let talk = self.models.talk.clone();
                let remove = Button::icon(
                    ("remove", index),
                    Icon::Close,
                    format!("Remove {}", it.label),
                )
                .icon_size(12.0)
                .height(18.0)
                .on_press(move |_, _, cx| {
                    talk.update(cx, |talk, cx| talk.remove_chip(index, cx));
                });
                chip(("chip", index), it, &self.models, cx)
                    .role(Role::Group)
                    .aria_label(it.label.clone())
                    .pr(px(3.0))
                    .child(remove)
            })
            .collect();
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.0))
                .children(row)
                .into_any_element(),
        )
    }

    fn add_menu(&self, cx: &mut Context<Self>) -> Button {
        let this = cx.entity();
        Button::icon("attach", Icon::Plus, "Add to the message").on_press(
            move |press, window, cx| {
                let (files, selection) = (this.clone(), this.clone());
                let has_selection = !this.read(cx).models.session.read(cx).selected.is_empty();
                let what = match has_selection {
                    true => "The selected item",
                    false => "This moment",
                };
                let entries = vec![
                    Item::new("Files or pictures…", move |_, cx| {
                        Self::choose_files(&files, cx);
                    })
                    .icon(Icon::Attach)
                    .into(),
                    Item::new(what, move |window, cx| {
                        selection.update(cx, |this, cx| this.add_selection(window, cx));
                    })
                    .icon(Icon::Select)
                    .key("⌘L")
                    .into(),
                ];
                Popups::menu_above(press, entries, window, cx);
            },
        )
    }

    fn choose_files(this: &Entity<Self>, cx: &mut App) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Add".into()),
        });
        let this = this.downgrade();
        cx.spawn(async move |cx| {
            let Ok(Ok(Some(paths))) = asked.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.add_files(&ExternalPaths(paths.into()), cx);
            })
            .ok();
        })
        .detach();
    }

    fn model_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let talk = self.models.talk.read(cx);
        let model = talk.model().map(|it| it.name.clone()).unwrap_or_default();
        let effort = talk.effort.name();
        let models = self.models.clone();
        Button::quiet("model", model.clone())
            .named(format!("Model, {model}, {effort} effort"))
            .size(theme::SMALL)
            .padding(6.0)
            .second(effort)
            .chevron()
            .on_press(move |press, window, cx| models_menu(&models, press, window, cx))
            .into_any_element()
    }

    fn access_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let access = self.models.talk.read(cx).access;
        let talk = self.models.talk.clone();
        Button::quiet("access", access.name())
            .named(format!("What the agent may do, {}", access.name()))
            .size(theme::SMALL)
            .padding(6.0)
            .colour(theme::TEXT_2)
            .chevron()
            .on_press(move |press, window, cx| {
                let entries = Access::ALL.map(|choice| {
                    let talk = talk.clone();
                    let item = Item::new(choice.name(), move |_, cx| {
                        talk.update(cx, |talk, cx| {
                            talk.access = choice;
                            cx.notify();
                        });
                    });
                    Entry::from(item.key(meaning(choice)).checked(choice == access))
                });
                Popups::menu_above(press, entries.into(), window, cx);
            })
            .into_any_element()
    }

    fn context_ring(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let talk = self.models.talk.read(cx);
        let fill = talk.agent()?.context.filter(|fill| fill.part() >= HALF)?;
        let part = fill.part();
        let colour = match part {
            part if part >= 0.95 => theme::ERROR,
            part if part >= 0.8 => theme::WARNING,
            _ => theme::TEXT_2,
        };
        let models = self.models.clone();
        let name = format!("Context {} % full", (part * 100.0).round());
        let ring = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                paint_arc(bounds, 1.0, theme::BORDER_STRONG, window);
                paint_arc(bounds, part as f32, colour, window);
            },
        )
        .size(px(14.0));
        let button = div()
            .id("context")
            .role(Role::Button)
            .aria_label(name.clone())
            .tab_index(0)
            .size(px(theme::CONTROL))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|style| style.bg(theme::HOVER))
            .focus_visible(crate::parts::ring)
            .tooltip(Tip::view(
                name.into(),
                SharedString::default(),
                Some(filling(&fill).into()),
            ))
            .tooltip_show_delay(theme::TOOLTIP_AFTER)
            .on_click(move |event, window, cx| {
                let at = event.position();
                let press = Press {
                    bounds: Bounds::new(at, gpui::size(px(1.0), px(1.0))),
                };
                let talk = models.talk.clone();
                let compact = Item::new("Compact this chat", move |_, cx| {
                    talk.read(cx).order_agent(|agent| Order::Compact { agent });
                });
                let busy = models.talk.read(cx).is_working();
                let compact = compact.disabled(busy.then_some("The agent is working"));
                Popups::menu_above(&press, vec![compact.into()], window, cx);
            })
            .child(ring);
        Some(button.into_any_element())
    }

    fn send_or_stop(&self, cx: &mut Context<Self>) -> Button {
        let is_working = self.models.talk.read(cx).is_working();
        let is_empty = self.draft.read(cx).value().trim().is_empty();
        let has_chips = !self.models.talk.read(cx).chips.is_empty();
        if is_working && is_empty && !has_chips {
            let talk = self.models.talk.clone();
            return Button::icon("stop", Icon::Stop, "Stop the agent")
                .height(theme::CONTROL)
                .icon_size(11.0)
                .round()
                .filled()
                .colour(theme::TEXT)
                .on_press(move |_, _, cx| {
                    talk.read(cx).order_agent(|agent| Order::Stop { agent })
                });
        }
        let this = cx.entity();
        let name = if is_working {
            "Send when this turn ends"
        } else {
            "Send"
        };
        let reason = (is_empty && !has_chips).then_some("Write something first");
        send_button()
            .named(name)
            .key("↩")
            .disabled(reason)
            .on_press(move |_, window, cx| {
                this.update(cx, |this, cx| this.send(window, cx));
            })
    }
}

/// Which model works on the next message, and how hard.
pub fn models_menu(models: &Models, press: &Press, window: &mut Window, cx: &mut App) {
    let talk = models.talk.read(cx);
    let current = talk.model().map(|it| it.id.clone());
    let effort = talk.effort;
    let mut entries: Vec<Entry> = Vec::new();
    for provider in [Provider::Claude, Provider::Codex] {
        let own = talk
            .state()
            .models
            .iter()
            .filter(|it| it.provider == provider);
        for model in own {
            let (talk, id) = (models.talk.clone(), model.id.clone());
            let item = Item::new(model.name.clone(), move |_, cx| {
                talk.update(cx, |talk, cx| talk.set_model(&id, cx));
            });
            let is_current = Some(&model.id) == current.as_ref();
            entries.push(item.key(model.detail.clone()).checked(is_current).into());
        }
        entries.push(Entry::Line);
    }
    for choice in Effort::ALL {
        let talk = models.talk.clone();
        let item = Item::new(format!("{} effort", choice.name()), move |_, cx| {
            talk.update(cx, |talk, cx| {
                talk.effort = choice;
                cx.notify();
            });
        });
        entries.push(item.checked(choice == effort).into());
    }
    entries.push(Entry::Note(NOTICE.into()));
    Popups::menu_above(press, entries, window, cx);
}

/// The keys of the request above were pressed in an empty composer.
pub struct Answered {
    pub is_yes: bool,
}

impl gpui::EventEmitter<Answered> for Composer {}

fn meaning(access: Access) -> &'static str {
    match access {
        Access::Look => "Never changes the project",
        Access::Ask => "Asks before big changes",
        Access::Auto => "Asks only for spending and risky commands",
    }
}

fn filling(fill: &Fill) -> String {
    let part = |tokens: f64| (tokens / fill.window * 100.0).round();
    format!(
        "Instructions and tools {} %, this chat {} %, the last message {} %",
        part(fill.tools),
        part(fill.talk),
        part(fill.message)
    )
}

fn paint_arc(bounds: Bounds<Pixels>, part: f32, colour: gpui::Rgba, window: &mut Window) {
    const STEPS: usize = 48;
    let radius = f32::from(bounds.size.width) / 2.0 - 1.0;
    let centre = bounds.center();
    let at = |step: usize| {
        let turn = part * step as f32 / STEPS as f32 * std::f32::consts::TAU;
        point(
            centre.x + px(radius * turn.sin()),
            centre.y - px(radius * turn.cos()),
        )
    };
    let mut path = PathBuilder::stroke(px(2.0));
    path.move_to(at(0));
    for step in 1..=STEPS {
        path.line_to(at(step));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

/// The field with its rows, as in the chat and on Welcome.
pub fn composer(
    name: &'static str,
    draft: &Entity<TextareaState>,
    lines: f32,
    left: Vec<AnyElement>,
    right: Vec<AnyElement>,
) -> impl IntoElement {
    let field = Textarea::new(draft)
        .appearance(false)
        .bordered(false)
        .aria_label(name);
    frame(
        div().min_h(px(lines)).pt(px(4.0)).child(field),
        None,
        left,
        right,
    )
}

fn frame(
    field: gpui::Div,
    chips: Option<AnyElement>,
    left: Vec<AnyElement>,
    right: Vec<AnyElement>,
) -> gpui::Stateful<gpui::Div> {
    let row = |items: Vec<AnyElement>| div().flex().items_center().gap(px(2.0)).children(items);
    div()
        .id("composer")
        .role(Role::Group)
        .aria_label("Composer")
        .flex()
        .flex_col()
        .rounded(theme::RADIUS_SHEET)
        .bg(theme::RAISED)
        .border_1()
        .border_color(theme::BORDER_STRONG)
        .p(px(8.0))
        .gap(px(6.0))
        .type_size(theme::CHAT)
        .child(field)
        .children(chips.map(|chips| div().px(px(4.0)).child(chips)))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(row(left))
                .child(row(right)),
        )
}

pub fn send_button() -> Button {
    Button::icon("send", Icon::Send, "Send")
        .height(theme::CONTROL)
        .round()
        .filled()
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let field = Textarea::new(&self.draft)
            .appearance(false)
            .bordered(false)
            .aria_label("Message to the agent")
            .on_paste(move |item, _, cx| {
                this.update(cx, |this, cx| this.paste(item, cx))
                    .unwrap_or(false)
            });
        let field = div().min_h(px(28.0)).pt(px(4.0)).child(field);
        let field = self.with_keys(field, cx);
        let left = vec![
            self.add_menu(cx).into_any_element(),
            self.model_button(cx),
            self.access_button(cx),
        ];
        let mut right: Vec<AnyElement> = self.context_ring(cx).into_iter().collect();
        right.push(self.send_or_stop(cx).into_any_element());
        let is_focused = self.draft.read(cx).focus_handle(cx).is_focused(window);
        let frame = frame(field, self.chips(cx), left, right)
            .when(is_focused, |it| it.border_color(theme::CONTROL_OUTLINE))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                cx.stop_propagation();
                this.add_files(paths, cx);
                this.focus(window, cx);
            }));
        div()
            .relative()
            .flex_none()
            .p(px(12.0))
            .children(self.suggestions(cx))
            .child(frame)
    }
}

impl Composer {
    /// Files and pictures become chips. Words go into the text.
    fn paste(&mut self, item: &gpui::ClipboardItem, cx: &mut Context<Self>) -> bool {
        let mut took = false;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    let picture = Chip {
                        kind: ChipKind::Image {
                            format: image.format.mime_type().to_string(),
                            bytes: std::sync::Arc::new(image.bytes.clone()),
                        },
                        label: "Pasted picture".to_string(),
                        frame: None,
                        picture: None,
                    };
                    self.add(picture, cx);
                    took = true;
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    self.add_files(paths, cx);
                    took = true;
                }
                _ => {}
            }
        }
        took
    }
}

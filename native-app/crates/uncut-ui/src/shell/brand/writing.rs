//! A skill or a brief, open: to read when somebody else brings it, to write when it is the user's.

use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    ScrollHandle, Styled as _, Task, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};

use super::piece::{Kind, Piece};
use super::pieces::{ask_before, back, hint, page, paper};
use crate::desk::Models;
use crate::parts::{Button, Popups, TextField, words};
use crate::theme;

const SAVED_AFTER: Duration = Duration::from_millis(600);
const PLACES: &str = "Uncut fills {{project}}, {{footage}}, {{music}}, {{tempo}}, {{beats}}, {{canvas}}, {{length}}, {{kit}}, {{palette}}, {{fonts}}, {{logos}} and {{tagline}} from the project.";

type Close = Box<dyn Fn(&mut Window, &mut App)>;

pub struct Writing {
    models: Models,
    piece: Piece,
    name: Entity<InputState>,
    description: Entity<InputState>,
    body: Entity<TextareaState>,
    saving: Option<Task<()>>,
    close: Close,
    scroll: ScrollHandle,
}

impl Writing {
    pub fn new(
        models: Models,
        piece: Piece,
        close: Close,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let line =
            |value: &str, hint: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(hint)
                        .default_value(value.to_string())
                });
                cx.subscribe_in(&input, window, Self::typed).detach();
                input
            };
        let name = line(&piece.name, "Name", window, cx);
        let description = line(&piece.description, "What it is for", window, cx);
        let body = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(8, 400)
                .placeholder("What the agent should do")
                .default_value(piece.body.clone())
        });
        cx.subscribe_in(&body, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.take(window, cx);
            }
        })
        .detach();
        Self {
            models,
            piece,
            name,
            description,
            body,
            saving: None,
            close,
            scroll: ScrollHandle::new(),
        }
    }

    fn typed(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            self.take(window, cx);
        }
    }

    fn take(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.piece.name = self.name.read(cx).value().trim().to_string();
        self.piece.description = self.description.read(cx).value().trim().to_string();
        self.piece.body = self.body.read(cx).value().to_string();
        self.saving = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SAVED_AFTER).await;
            this.update_in(cx, |this, window, cx| this.save(window, cx))
                .ok();
        }));
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saving = None;
        if !self.piece.name.is_empty() {
            self.piece.clone().save(&self.models.kits, window, cx);
        }
    }

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving.is_some() {
            self.save(window, cx);
        }
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle(window, cx);
        (self.close)(window, cx);
    }

    /// The fields hold another piece from here on.
    fn become_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle(window, cx);
        self.piece = self.piece.copy(self.models.kits.read(cx));
        let name = self.piece.name.clone();
        self.name
            .update(cx, |input, cx| input.set_value(name, window, cx));
        self.save(window, cx);
        cx.notify();
    }

    fn ask_to_delete(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (piece, kits) = (self.piece.clone(), self.models.kits.clone());
        let this = cx.entity();
        ask_before(
            format!("Delete {}?", piece.name),
            "No undo brings it back.",
            format!("Delete the {}", piece.kind.word()),
            move |window, cx| {
                piece.delete(&kits, window, cx);
                this.update(cx, |this, cx| {
                    this.saving = None;
                    (this.close)(window, cx);
                });
            },
            window,
            cx,
        );
    }

    fn buttons(&self, cx: &Context<Self>) -> AnyElement {
        let (piece, kits) = (self.piece.clone(), self.models.kits.clone());
        let this = cx.entity();
        let to_chat = Button::secondary("to-chat", "Use in chat").on_press(move |_, window, cx| {
            this.update(cx, |this, cx| this.settle(window, cx));
            piece.to_chat(&kits, window, cx);
        });
        let copy = Button::quiet("duplicate", "Duplicate")
            .on_press(cx.listener(|this, _, window, cx| this.become_copy(window, cx)));
        let delete = self.piece.is_own().then(|| {
            Button::quiet("delete-it", "Delete…")
                .on_press(cx.listener(|this, _, window, cx| this.ask_to_delete(window, cx)))
        });
        div()
            .flex()
            .gap(px(4.0))
            .child(to_chat)
            .child(copy)
            .children(delete)
            .into_any_element()
    }

    fn to_read(&self) -> Vec<AnyElement> {
        let owner = self.piece.owner.clone().unwrap_or_default();
        let paragraphs = self.piece.body.split("\n\n").map(|part| {
            words(part.trim().to_string(), theme::SMALL, theme::TEXT_2)
                .whitespace_normal()
                .into_any_element()
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .children(paragraphs)
            .into_any_element();
        let from = format!("Comes with {owner}. Duplicate it to change it.");
        vec![
            words(self.piece.description.clone(), theme::BODY, theme::TEXT)
                .whitespace_normal()
                .into_any_element(),
            hint(from),
            body,
        ]
    }

    fn to_write(&self, window: &Window, cx: &App) -> Vec<AnyElement> {
        let places = (self.piece.kind == Kind::Template).then(|| hint(PLACES));
        let fields = [
            TextField::new("Name", &self.name).into_any_element(),
            TextField::new("What it is for", &self.description).into_any_element(),
            paper("What the agent should do", &self.body, window, cx),
        ];
        fields.into_iter().chain(places).collect()
    }
}

impl Render for Writing {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.piece.is_own() {
            true => self.to_write(window, cx),
            false => self.to_read(),
        };
        let this = cx.entity();
        let title = match self.piece.name.is_empty() {
            true => format!("New {}", self.piece.kind.word()),
            false => self.piece.name.clone(),
        };
        let leave = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.leave(window, cx));
        };
        let content = std::iter::once(self.buttons(cx)).chain(content);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(back(title, leave, None))
            .child(page(self.piece.kind.word(), &self.scroll, content))
    }
}

pub fn open_menu_of(
    piece: &Piece,
    kits: &Entity<crate::kits::Kits>,
    at: gpui::Point<gpui::Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    use crate::parts::{Entry, Item};
    let (used, copied, gone) = (piece.clone(), piece.clone(), piece.clone());
    let (to_chat, copies, goes) = (kits.clone(), kits.clone(), kits.clone());
    let mut entries: Vec<Entry> = vec![
        Item::new("Use in chat", move |window, cx| {
            used.to_chat(&to_chat, window, cx);
        })
        .into(),
        Item::new("Duplicate", move |window, cx| {
            let copy = copied.copy(copies.read(cx));
            copy.save(&copies, window, cx);
        })
        .into(),
    ];
    if piece.is_own() {
        let delete = Item::new("Delete…", move |window, cx| {
            let (gone, goes) = (gone.clone(), goes.clone());
            ask_before(
                format!("Delete {}?", gone.name),
                "No undo brings it back.",
                format!("Delete the {}", gone.kind.word()),
                move |window, cx| gone.delete(&goes, window, cx),
                window,
                cx,
            );
        });
        entries.extend([Entry::Line, delete.danger().into()]);
    }
    Popups::menu_of(piece.kind.word(), at, entries, window, cx);
}

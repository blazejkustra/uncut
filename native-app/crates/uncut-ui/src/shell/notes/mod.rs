//! The library's list of review notes: what somebody wrote on a review page.

mod bring;

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use uncut_model::ReviewNote;

pub use self::bring::{ask_about_note, choose_notes, paste_notes, take_notes};
use crate::assets::Icon;
use crate::desk::Models;
use crate::menus::{Act, On, note_menu};
use crate::number::clock;
use crate::parts::{Button, Popups, Scrollbar, bottom_fade, nothing, ring, words};
use crate::theme;

const SIDE: f32 = 16.0;
/// Said of a note whose moment was cut out of the film.
pub const SHOT_GONE: &str = "Its shot isn't in the film any more";

pub fn has_notes(models: &Models, cx: &App) -> bool {
    let board = models.session.read(cx).kept_board();
    board.is_some_and(|board| board.project.review_notes.iter().flatten().next().is_some())
}

/// Puts the playhead on a note, and shows what it marks in the picture.
pub fn go_to_note(note: &ReviewNote, models: &Models, cx: &mut App) {
    let (frame, id) = (note.frame, note.id.clone());
    models.transport.update(cx, |transport, cx| {
        transport.pause();
        transport.seek(frame, cx);
    });
    models
        .desk
        .update(cx, |desk, cx| desk.show_note(Some(id), cx));
}

pub struct NoteList {
    models: Models,
    scroll: ScrollHandle,
}

impl NoteList {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn tools(models: &Models) -> AnyElement {
        let models = models.clone();
        Button::icon("import-notes", Icon::Plus, "Import review notes")
            .on_press(move |_, window, cx| choose_notes(&models, window, cx))
            .into_any_element()
    }

    fn row(&self, note: &ReviewNote, fps: f64, cx: &Context<Self>) -> AnyElement {
        let is_resolved = note.resolved == Some(true);
        let is_shown = self.models.desk.read(cx).note.as_ref() == Some(&note.id);
        let time = clock(note.frame / fps);
        let on = On {
            frame: note.frame,
            note: Some(note.id.clone()),
            ..On::here(&self.models, cx)
        };
        let ink = |ink| if is_resolved { theme::TEXT_3 } else { ink };
        let author = note.author.clone().unwrap_or_default();
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(words(time.clone(), theme::SMALL, ink(theme::WARNING)))
            .child(
                words(author, theme::SMALL, ink(theme::TEXT_2))
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(self.resolve(&on, is_resolved))
            .child(self.more(&on));
        let text = SharedString::from(note.text.clone());
        let is_lost = note.lost.is_some();
        let gone = if is_lost {
            format!(". {SHOT_GONE}")
        } else {
            String::new()
        };
        let (models, chosen) = (self.models.clone(), note.clone());
        let (menu_models, menu_on) = (self.models.clone(), on);
        div()
            .id(SharedString::from(format!("row-{}", note.id)))
            .role(Role::Button)
            .aria_label(format!("Note at {time}: {text}{gone}"))
            .tab_index(0)
            .focus_visible(ring)
            .flex()
            .flex_none()
            .flex_col()
            .pl(px(10.0))
            .pr(px(4.0))
            .pb(px(10.0))
            .pt(px(2.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|style| style.bg(theme::HOVER))
            .bg(if is_shown {
                theme::RAISED
            } else {
                theme::CLEAR
            })
            .on_click(move |_, _, cx| go_to_note(&chosen, &models, cx))
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                let entries = note_menu(menu_on.clone(), &menu_models, cx);
                Popups::menu_of("Review note", event.position, entries, window, cx);
            })
            .child(head)
            .child(
                words(text, theme::BODY, ink(theme::TEXT))
                    .whitespace_normal()
                    .pr(px(8.0)),
            )
            .children(is_lost.then(|| words(SHOT_GONE, theme::SMALL, theme::TEXT_2)))
            .into_any_element()
    }

    fn resolve(&self, on: &On, is_resolved: bool) -> Button {
        let (models, on) = (self.models.clone(), on.clone());
        let name = if is_resolved { "Reopen" } else { "Resolve" };
        Button::icon(
            SharedString::from(format!("resolve-{}", on.note.as_deref().unwrap_or(""))),
            Icon::Check,
            name,
        )
        .selected(is_resolved)
        .without_fill()
        .on_press(move |_, window, cx| Act::ResolveNote.run(&on, &models, window, cx))
    }

    fn more(&self, on: &On) -> Button {
        let (models, on) = (self.models.clone(), on.clone());
        Button::icon(
            SharedString::from(format!("more-{}", on.note.as_deref().unwrap_or(""))),
            Icon::More,
            "More",
        )
        .on_press(move |press, window, cx| {
            let entries = note_menu(on.clone(), &models, cx);
            Popups::menu_under_right(press, entries, window, cx);
        })
    }

    fn foot(&self, open: usize) -> AnyElement {
        let models = self.models.clone();
        let content = match open {
            0 => words("Every note is resolved.", theme::SMALL, theme::TEXT_2).into_any_element(),
            _ => Button::secondary("notes-to-agent", "Ask the agent to address them")
                .on_press(move |_, window, cx| ask_about_note(None, &models, window, cx))
                .into_any_element(),
        };
        div()
            .flex()
            .flex_none()
            .px(px(SIDE))
            .py(px(12.0))
            .border_t_1()
            .border_color(theme::BORDER)
            .child(content)
            .into_any_element()
    }
}

impl Render for NoteList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let board = self.models.session.read(cx).kept_board();
        let notes = board.iter().flat_map(|board| {
            let notes = board.project.review_notes.iter().flatten();
            notes.map(|note| (note.clone(), board.fps))
        });
        let mut notes: Vec<(ReviewNote, f64)> = notes.collect();
        let is_open = |note: &ReviewNote| note.resolved != Some(true);
        let open = notes.iter().filter(|(note, _)| is_open(note)).count();
        notes.sort_by_key(|(note, _)| !is_open(note));
        let around = div().flex_1().min_h_0().flex().flex_col();
        if notes.is_empty() {
            let next = "Export a review page, send it, and import what comes back.";
            return around.child(nothing("No review notes", next));
        }
        let rows = notes.iter().map(|(note, fps)| self.row(note, *fps, cx));
        let list = div()
            .id("notes")
            .role(Role::List)
            .aria_label("Review notes")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(SIDE - 10.0))
            .pb(px(12.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(rows.collect::<Vec<_>>());
        around
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .child(bottom_fade(&self.scroll, theme::PANEL))
                    .child(Scrollbar::new("notes-scrollbar", &self.scroll)),
            )
            .child(self.foot(open))
    }
}

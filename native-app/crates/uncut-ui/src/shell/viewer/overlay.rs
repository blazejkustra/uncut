//! What lies over the picture. It takes the pointer, so nothing reaches the player's view.

use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, DragMoveEvent, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_core::source::media_of;
use uncut_model::{Item, ItemType};

use super::agent_change::AgentChange;
use super::area::AreaPick;
use super::follow::FollowPick;
use super::framing::{Framing, PictureArea};
use super::on_picture::OnPicture;
use super::pointed::Pointed;
use super::source::SourcePicture;
use super::spot::NoteSpot;
use crate::assets::Icon;
use crate::copies::{Copies, Note};
use crate::desk::Models;
use crate::parts::{Toasts, go_home, icon, words};
use crate::shell::takes_files;
use crate::theme;
use crate::timeline::incoming::{EffectDrag, NewDrag};
use crate::transport::Transport;

pub struct Overlay {
    models: Models,
    toasts: Entity<Toasts>,
    pointed: Pointed,
    area: Entity<AreaPick>,
    follow: Entity<FollowPick>,
    source: Entity<SourcePicture>,
    spot: Entity<NoteSpot>,
    change: Entity<AgentChange>,
    pub on_picture: Entity<OnPicture>,
    pub notes: Vec<Note>,
}

impl Overlay {
    pub fn new(
        models: Models,
        toasts: Entity<Toasts>,
        picture: PictureArea,
        framing: Entity<Framing>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.stills, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.slip, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.transport, |this, _, cx| this.renew_notes(cx))
            .detach();
        cx.observe(&models.copies, |this, _, cx| this.renew_notes(cx))
            .detach();
        Self {
            on_picture: cx.new(|cx| OnPicture::new(models.clone(), picture.clone(), framing, cx)),
            area: cx.new(|cx| AreaPick::new(models.clone(), picture.clone(), cx)),
            follow: cx.new(|cx| FollowPick::new(models.clone(), picture.clone(), cx)),
            change: cx.new(|cx| AgentChange::new(models.clone(), window, cx)),
            source: cx.new(|cx| SourcePicture::new(models.clone(), cx)),
            spot: cx.new(|cx| NoteSpot::new(models.clone(), picture.clone(), cx)),
            models,
            toasts,
            pointed: Pointed::new(picture),
            notes: Vec::new(),
        }
    }
}

impl Overlay {
    fn renew_notes(&mut self, cx: &mut Context<Self>) {
        let notes = notes_of(self.models.transport.read(cx), self.models.copies.read(cx));
        if notes != self.notes {
            self.notes = notes;
            cx.notify();
        }
    }

    /// Whether a drag is over the picture's place and not over the library in front of it.
    fn is_over(
        &self,
        bounds: Bounds<Pixels>,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let sizes = self
            .models
            .desk
            .update(cx, |desk, _| desk.sizes_now(window));
        let is_covered = sizes.drawer && at.x < px(sizes.library);
        bounds.contains(&at) && !is_covered
    }

    /// A drag went elsewhere or was given up.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.pointed.leave(&self.models, cx);
    }

    /// What takes the place of the picture during a slip or a roll.
    fn frames(&self, cx: &App) -> Option<AnyElement> {
        if self.models.slip.read(cx).is_open() {
            return Some(self.models.slip.clone().into_any_element());
        }
        let shown = self.models.stills.read(cx).shown()?;
        let pair = div()
            .absolute()
            .inset_0()
            .p(px(14.0))
            .bg(theme::STAGE)
            .child(shown.pair());
        Some(pair.into_any_element())
    }
}

fn notes_of(transport: &Transport, copies: &Copies) -> Vec<Note> {
    if let Some(source) = transport.source() {
        let trouble = transport.trouble(&source.media.id);
        return trouble
            .map(|why| Note::trouble(why.to_string()))
            .into_iter()
            .collect();
    }
    let Some(timeline) = transport.timeline() else {
        return Vec::new();
    };
    let project = timeline.project();
    let last = (transport.end() - 1.0).max(0.0);
    let frame = transport.frame().min(last);
    let mut notes: Vec<Note> = Vec::new();
    for playing in timeline.items_in(frame..frame + 1.0) {
        let item = &playing.item;
        let trouble = media_of(project, item).and_then(|media| {
            let why = transport.trouble(&media.id)?;
            Some(format!("{}: {why}", media.name))
        });
        let trouble = trouble.or_else(|| {
            let why = transport.trouble(&item.id)?;
            Some(why.to_string())
        });
        let trouble = trouble.or_else(|| ended_format(item)).map(Note::trouble);
        let note = trouble.or_else(|| copies.lacks_backwards(project, &playing));
        if let Some(note) = note
            && !notes.contains(&note)
        {
            notes.push(note);
        }
    }
    notes
}

/// Graphics from the time when the preview was a web page.
fn ended_format(item: &Item) -> Option<String> {
    let source = item.src.as_deref().unwrap_or_default();
    if item.item_type != ItemType::Graphic || source.ends_with(".js") {
        return None;
    }
    let file = source.rsplit('/').next().unwrap_or_default();
    Some(format!(
        "{file}: HTML graphics are no longer supported. Ask the agent to make it again."
    ))
}

fn plate(text: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .max_w_full()
        .items_center()
        .gap(px(6.0))
        .px(px(8.0))
        .py(px(4.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::faded(0x000000, 0.72))
        .child(text)
}

fn note(note: &Note) -> AnyElement {
    let text = &note.text;
    let sign = match note.is_trouble {
        true => icon(Icon::Warning, 13.0, theme::WARNING),
        false => icon(Icon::Info, 13.0, theme::TEXT_3),
    };
    let line = words(text.clone(), theme::SMALL, theme::TEXT_2)
        .min_w_0()
        .truncate();
    plate(sign)
        .id(text.clone())
        .role(Role::Status)
        .aria_label(text.clone())
        .child(line)
        .into_any_element()
}

impl Render for Overlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_compared = self.models.desk.read(cx).compared.is_some();
        let before = is_compared.then(|| plate(words("Before", theme::SMALL, theme::TEXT)));
        let corner = div()
            .absolute()
            .top(px(12.0))
            .left(px(12.0))
            .right(px(12.0))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(6.0))
            .children(before)
            .children(self.notes.iter().map(note));
        let over = div()
            .id("viewer-overlay")
            .size_full()
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, |_, window, cx| go_home(window, cx))
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    this.pointed
                        .open_menu(event.position, &this.models, window, cx);
                }),
            )
            .on_drag_move(
                cx.listener(|this, moved: &DragMoveEvent<NewDrag>, window, cx| {
                    let drag = moved.drag(cx).clone();
                    match this.is_over(moved.bounds, moved.event.position, window, cx) {
                        true => {
                            this.pointed
                                .carry_new(&drag, moved.event.position, &this.models, cx)
                        }
                        false => this.leave(cx),
                    }
                }),
            )
            .on_drag_move(
                cx.listener(|this, moved: &DragMoveEvent<EffectDrag>, window, cx| {
                    let applied = moved.drag(cx).applied.clone();
                    match this.is_over(moved.bounds, moved.event.position, window, cx) {
                        true => this.pointed.carry_effect(
                            &applied,
                            moved.event.position,
                            &this.models,
                            cx,
                        ),
                        false => this.leave(cx),
                    }
                }),
            )
            .on_drop(cx.listener(|this, drag: &EffectDrag, window, cx| {
                this.pointed
                    .take_effect(&drag.applied, &this.models, window, cx);
                go_home(window, cx);
            }))
            .on_drop(cx.listener(|this, drag: &NewDrag, window, cx| {
                this.pointed.take(drag, &this.models, window, cx);
                go_home(window, cx);
            }))
            .child(self.on_picture.clone())
            .child(self.spot.clone())
            .children(self.frames(cx))
            .child(self.area.clone())
            .child(self.follow.clone())
            .child(self.source.clone())
            .child(corner)
            .child(self.models.glimpse.clone())
            .child(self.change.clone())
            .child(self.toasts.clone());
        takes_files(over, &self.models)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField;

    use super::*;

    fn note_of_graphic(source: &str) -> Option<String> {
        let item =
            json!({ "id": "g", "type": "graphic", "src": source, "start": 0, "duration": 30 });
        ended_format(&Item::from_value(item).unwrap())
    }

    #[test]
    fn a_graphic_of_the_ended_format_is_named() {
        assert_eq!(
            note_of_graphic("graphics/panel.html").unwrap(),
            "panel.html: HTML graphics are no longer supported. Ask the agent to make it again."
        );
        assert_eq!(note_of_graphic("graphics/panel.js"), None);
    }
}

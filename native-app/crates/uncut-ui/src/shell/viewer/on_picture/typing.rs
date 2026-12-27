//! A text typed where it stands in the picture.

use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Styled as _, Subscription, Window, div, px,
};
use gpui_kit::component::input::{Enter, Escape, InputEvent, Textarea, TextareaState};
use uncut_core::text::Align;
use uncut_model::{Id, ItemType};

use super::OnPicture;
use crate::accent::accent_button;
use crate::menus::{Ask, ask_panel};
use crate::session::Pick;
use crate::theme;
use crate::timeline::plan::set_text;
use crate::values::{Keep, apply, text_look};

/// Points of the letters while they are typed, however small or large they are in the picture.
const LETTERS: (f64, f64) = (13.0, 160.0);
const LEAST_WIDTH: f32 = 140.0;

pub struct Typing {
    pub id: Id,
    input: Entity<TextareaState>,
    kept: String,
    _events: Subscription,
}

impl OnPicture {
    /// A component has several fields, which are in the Inspector.
    fn write_component(&self, id: &Id, cx: &mut Context<Self>) {
        let session = self.models.session.clone();
        session.update(cx, |session, cx| session.select(id, Pick::Only, false, cx));
        ask_panel(Ask::WriteComponent(id.clone()), &self.models, cx);
    }

    /// Opens the field over a text, or those of a component. False for anything else.
    pub(super) fn type_into(
        &mut self,
        id: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let board = self.models.session.read(cx).kept_board();
        let Some(board) = board else { return false };
        let Some(clip) = board.clip(id) else {
            return false;
        };
        match clip.item.item_type {
            ItemType::Text => {}
            ItemType::Component => {
                self.write_component(id, cx);
                return true;
            }
            _ => return false,
        }
        let kept = clip.item.text.clone().unwrap_or_default();
        let shown = kept.clone();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 12)
                .default_value(shown)
        });
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Change => this.show_typed(window, cx),
            InputEvent::Blur => this.finish_typing(true, window, cx),
            _ => {}
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.typing = Some(Typing {
            id: id.clone(),
            input,
            kept,
            _events: events,
        });
        cx.notify();
        true
    }

    fn show_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(typing) = &self.typing else { return };
        let words = typing.input.read(cx).value().to_string();
        self.write(typing.id.clone(), words, Keep::Draft, window, cx);
    }

    fn write(
        &self,
        id: Id,
        words: String,
        keep: Keep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let models = self.models.clone();
        window.defer(cx, move |window, cx| {
            let planned = |board: &_, _| set_text(board, &id, &words);
            apply(&models, keep, planned, window, cx);
        });
    }

    pub(super) fn finish_typing(
        &mut self,
        keeps: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(typing) = self.typing.take() else {
            return;
        };
        let words = typing.input.read(cx).value().to_string();
        let is_new = words != typing.kept && !words.trim().is_empty();
        let keep = match keeps && is_new {
            true => Keep::Edit,
            false => Keep::Nothing,
        };
        self.write(typing.id, words, keep, window, cx);
        cx.notify();
    }

    fn leave_typing(&mut self, keeps: bool, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.finish_typing(keeps, window, cx);
        window.focus(&self.focus, cx);
    }

    pub(super) fn typing_field(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.typing.as_ref()?.id.clone();
        let sight = self.sight(cx)?;
        let shape = self.shape_of(&id, cx)?;
        let board = self.models.session.read(cx).kept_board()?;
        let clip = board.clip(&id)?;
        let look = text_look(&board, &clip.item);
        let style = clip.item.style.as_ref();
        let own = |key: &str| style.and_then(|style| style.get(key));
        let weight = own("weight").and_then(|weight| weight.as_f64());
        let weight = weight.unwrap_or(look.look.weight) as f32;
        let height = own("lineHeight").and_then(|height| height.as_f64());
        let height = height.unwrap_or(look.look.line_height) as f32;
        let align = own("align").and_then(|align| align.as_str());
        let align = align.or(look.look.align.map(name_of));
        let bounds = shape.bounds();
        let corner = sight.in_window((bounds.x, bounds.y)) - self.viewer.get().origin;
        let wide = px((bounds.w * sight.scale) as f32).max(px(LEAST_WIDTH));
        let letters = (look.place.size * sight.scale).clamp(LETTERS.0, LETTERS.1) as f32;
        let field = Textarea::new(&self.typing.as_ref()?.input)
            .text_size(px(letters))
            .line_height(px(letters * height.max(1.1)))
            .appearance(false)
            .bordered(false)
            .aria_label("Text in the picture");
        let field = div()
            .id("text-in-picture")
            .absolute()
            .left(corner.x - px(6.0))
            .top(corner.y - px(4.0))
            .w(wide + px(28.0))
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::faded(0x000000, 0.86))
            .border_1()
            .border_color(theme::ACCENT)
            .occlude()
            .font_weight(gpui::FontWeight(weight))
            .text_color(theme::WHITE)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                this.leave_typing(false, window, cx);
            }))
            .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                if !enter.shift {
                    this.leave_typing(true, window, cx);
                }
            }))
            .child(field)
            .child(self.accent(corner.y, cx)?);
        let field = match align {
            Some("center") => field.text_center(),
            Some("right") => field.text_right(),
            _ => field,
        };
        Some(field.into_any_element())
    }

    /// Above the field, or under it where there is no room.
    fn accent(&self, top: Pixels, cx: &mut Context<Self>) -> Option<Div> {
        let this = cx.weak_entity();
        let show = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.show_typed(window, cx)).ok();
        };
        let button = accent_button(&self.typing.as_ref()?.input, show);
        let plate = div()
            .absolute()
            .left_0()
            .my(px(4.0))
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::RAISED)
            .line_height(px(16.0))
            .child(button);
        Some(match top < px(36.0) {
            true => plate.top_full(),
            false => plate.bottom_full(),
        })
    }
}

fn name_of(align: Align) -> &'static str {
    match align {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
    }
}

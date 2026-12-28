//! A text typed where it stands in the picture. The picture itself shows the letters. The field that
//! takes them is out of sight, and only its caret and its selection are drawn here.

use std::ops::Range;

use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    MouseDownEvent, ParentElement as _, Pixels, Point, Styled as _, Subscription, Window, div, px,
};
use gpui_kit::base::actions::{SelectDown, SelectUp};
use gpui_kit::component::input::{
    Enter, Escape, InputEvent, MoveDown, MoveUp, Textarea, TextareaState,
};
use uncut_core::clip_box::Rect;
use uncut_engine::Letters;
use uncut_model::{Id, ItemType};

use super::OnPicture;
use super::handles::{Sight, paint_areas, paint_box};
use super::shape::Shape;
use crate::accent::accent_button;
use crate::menus::{Ask, ask_panel};
use crate::outlines::letters_of;
use crate::session::Pick;
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{Plan, set_text, show_text};
use crate::values::{Keep, apply_typed};

/// Points of the caret, and around the box of the text that still belong to it.
const CARET: f64 = 2.0;
const AROUND: f64 = 8.0;
/// Of the field that is out of sight, wide enough to keep a line in one piece.
const FIELD: f32 = 4000.0;

pub struct Typing {
    pub id: Id,
    input: Entity<TextareaState>,
    kept: String,
    /// The end of the selection that stays while the pointer moves the other one.
    held: Option<usize>,
    pub is_under_pointer: bool,
    _events: [Subscription; 2],
}

impl OnPicture {
    /// A component has several fields, which are in the Inspector.
    fn write_component(&self, id: &Id, cx: &mut Context<Self>) {
        let session = self.models.session.clone();
        session.update(cx, |session, cx| session.select(id, Pick::Only, false, cx));
        ask_panel(Ask::WriteComponent(id.clone()), &self.models, cx);
    }

    /// Puts the caret into a text, or opens the fields of a component. False for anything else.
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
        let caret = cx.observe(&input, |_, _, cx| cx.notify());
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.typing = Some(Typing {
            id: id.clone(),
            input,
            kept,
            held: None,
            is_under_pointer: true,
            _events: [events, caret],
        });
        self.show_typed(window, cx);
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
            let shown = |board: &Board| show_text(board, &id, &words);
            let typed = |board: &Board| match words.trim().is_empty() {
                true => Ok(Plan::default()),
                false => set_text(board, &id, &words),
            };
            apply_typed(&models, keep, shown, typed, window, cx);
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

    /// The letters as the picture shows them now, and the box they are in.
    fn typed_letters(&mut self, cx: &App) -> Option<(Letters, Shape)> {
        let id = self.typing.as_ref()?.id.clone();
        let shape = self.shape_of(&id, cx)?;
        let frame = self.models.transport.read(cx).frame();
        let timeline = self.models.session.read(cx).timeline()?;
        Some((letters_of(&timeline, frame, &id)?, shape))
    }

    /// The byte of the typed text at a point of the window. None beside the text.
    fn typed_at(&mut self, at: Point<Pixels>, sight: &Sight, cx: &App) -> Option<usize> {
        let (letters, shape) = self.typed_letters(cx)?;
        let (x, y) = shape.within(sight.on_canvas(at));
        let around = AROUND / sight.scale;
        let is_in = |at: f64, side: f64| (-around..=side + around).contains(&at);
        (is_in(x, shape.area.w) && is_in(y, shape.area.h)).then(|| letters.nearest(x, y))
    }

    /// Sets the caret, or selects a word or everything. False beside the text.
    pub(super) fn point_into_typed(
        &mut self,
        event: &MouseDownEvent,
        sight: &Sight,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(at) = self.typed_at(event.position, sight, cx) else {
            return false;
        };
        let Some(typing) = &mut self.typing else {
            return false;
        };
        let input = typing.input.read(cx);
        let words = input.value().to_string();
        let selected = match event.click_count {
            1 if event.modifiers.shift => between(resting_end(input), at),
            1 => at..at,
            2 => word_around(&words, at),
            _ => 0..words.len(),
        };
        typing.held = Some(if at < selected.end {
            selected.start
        } else {
            at.min(selected.start)
        });
        let is_reversed = at < selected.end && event.click_count == 1;
        typing.input.update(cx, |input, cx| {
            input.set_selected_range_with_direction(selected, is_reversed, cx);
        });
        true
    }

    /// True while there is a text to type into, which has the pointer then.
    pub(super) fn point_while_typing(
        &mut self,
        at: Point<Pixels>,
        sight: &Sight,
        cx: &mut Context<Self>,
    ) -> bool {
        let to = self.typed_at(at, sight, cx);
        let Some(typing) = &mut self.typing else {
            return false;
        };
        let is_under_pointer = to.is_some();
        if typing.is_under_pointer != is_under_pointer {
            typing.is_under_pointer = is_under_pointer;
            cx.notify();
        }
        if let Some((from, to)) = typing.held.zip(to)
            && from != to
        {
            typing.input.update(cx, |input, cx| {
                input.set_selected_range_with_direction(between(from, to), to < from, cx);
            });
        }
        true
    }

    pub(super) fn let_go_of_typed(&mut self) {
        if let Some(typing) = &mut self.typing {
            typing.held = None;
        }
    }

    /// Up and down go by the lines of the picture.
    fn step_lines(&mut self, lines: isize, selects: bool, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some((letters, _)) = self.typed_letters(cx) else {
            return;
        };
        let Some(typing) = &self.typing else { return };
        typing.input.update(cx, |input, cx| {
            let to = letters.lines_away(input.cursor(), lines);
            let from = if selects { resting_end(input) } else { to };
            input.set_selected_range_with_direction(between(from, to), to < from, cx);
        });
    }

    pub(super) fn paint_typing(&mut self, sight: &Sight, window: &mut Window, cx: &App) {
        let Some((letters, shape)) = self.typed_letters(cx) else {
            return;
        };
        let Some(typing) = &self.typing else { return };
        let input = typing.input.read(cx);
        paint_box(sight, &shape, theme::faded(0x4a9eff, 0.6), 1.0, window);
        for area in letters.between(input.selected_range()) {
            paint_areas(sight, &shape, &[area], theme::faded(0x4a9eff, 0.45), window);
        }
        paint_areas(
            sight,
            &shape,
            &[caret(&letters, input.cursor(), sight)],
            theme::ACCENT,
            window,
        );
    }

    pub(super) fn typing_field(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sight = self.sight(cx)?;
        let (letters, shape) = self.typed_letters(cx)?;
        let input = self.typing.as_ref()?.input.clone();
        let caret = caret(&letters, input.read(cx).cursor(), &sight);
        let origin = self.viewer.get().origin;
        let at = sight.in_window(shape.outside((caret.x, caret.y))) - origin;
        let field = Textarea::new(&input)
            .appearance(false)
            .bordered(false)
            .aria_label("Text in the picture");
        let field = div()
            .id("text-in-picture")
            .absolute()
            .left(at.x)
            .top(at.y)
            .size(px(1.0))
            .overflow_hidden()
            .opacity(0.0)
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                this.leave_typing(false, window, cx);
            }))
            .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                if !enter.shift {
                    this.leave_typing(true, window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.step_lines(-1, false, cx)))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.step_lines(1, false, cx)))
            .capture_action(cx.listener(|this, _: &SelectUp, _, cx| this.step_lines(-1, true, cx)))
            .capture_action(cx.listener(|this, _: &SelectDown, _, cx| this.step_lines(1, true, cx)))
            .child(div().w(px(FIELD)).child(field));
        let bounds = shape.bounds();
        let corner = sight.in_window((bounds.x, bounds.y)) - origin;
        let end = sight.in_window((bounds.x, bounds.y + bounds.h)) - origin;
        let whole = div().absolute().left_0().top_0();
        let whole = whole.child(field).child(self.accent(corner, end.y, cx)?);
        Some(whole.into_any_element())
    }

    /// Above the text, or under it where there is no room.
    fn accent(&self, corner: Point<Pixels>, end: Pixels, cx: &mut Context<Self>) -> Option<Div> {
        let this = cx.weak_entity();
        let show = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.show_typed(window, cx)).ok();
        };
        let button = accent_button(&self.typing.as_ref()?.input, show);
        let above = corner.y - px(theme::DENSE + 6.0);
        let top = if above < px(4.0) {
            end + px(6.0)
        } else {
            above
        };
        Some(
            div()
                .absolute()
                .left(corner.x.max(px(4.0)))
                .top(top)
                .occlude()
                .rounded(theme::RADIUS_CONTROL)
                .bg(theme::RAISED)
                .child(button),
        )
    }

    /// Where the caret is in the window, and the letters of the text in canvas pixels.
    #[cfg(feature = "driver")]
    pub(super) fn told_typing(&mut self, cx: &App) -> Option<serde_json::Value> {
        let sight = self.sight(cx)?;
        let (letters, shape) = self.typed_letters(cx)?;
        let input = self.typing.as_ref()?.input.read(cx);
        let caret = caret(&letters, input.cursor(), &sight);
        let middle = (caret.x + caret.w / 2.0, caret.y + caret.h / 2.0);
        let at = sight.in_window(shape.outside(middle));
        let selected = input.selected_range();
        Some(serde_json::json!({
            "caret": [f32::from(at.x), f32::from(at.y)],
            "selected": [selected.start, selected.end],
        }))
    }
}

/// In the box of the text, in canvas pixels.
fn caret(letters: &Letters, at: usize, sight: &Sight) -> Rect {
    let stop = letters.at(at);
    let wide = CARET / sight.scale;
    Rect {
        x: stop.x - wide / 2.0,
        y: stop.top,
        w: wide,
        h: stop.height,
    }
}

fn between(one: usize, other: usize) -> Range<usize> {
    one.min(other)..one.max(other)
}

/// The end of the selection that the caret isn't at.
fn resting_end(input: &TextareaState) -> usize {
    let selected = input.selected_range();
    if input.cursor() == selected.start {
        selected.end
    } else {
        selected.start
    }
}

fn word_around(words: &str, at: usize) -> Range<usize> {
    let ends = |letter: char| !letter.is_alphanumeric() && letter != '\'' && letter != '\u{2019}';
    let before = words[..at].char_indices().rev();
    let start = before.take_while(|(_, letter)| !ends(*letter)).last();
    let end = words[at..].find(ends).map_or(words.len(), |end| at + end);
    start.map_or(at, |(start, _)| start)..end
}

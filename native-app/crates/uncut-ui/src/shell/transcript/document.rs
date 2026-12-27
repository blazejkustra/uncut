//! The page itself: rows of words that the pointer and the keyboard pick.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, Context, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point,
    Role, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
};
use uncut_core::transcript::FillerKind;

use super::paint::{Line, Mark, paint, width_of};
use super::rows::{HEAD, Kind, LINE, Row, Rows};
use super::{Broken, SIDE, Transcript};
use crate::number::clock;
use crate::parts::{Look as _, Scrollbar, words};
use crate::theme;
use crate::words::{Block, Page};

/// Drawn beyond what shows, so that a turn of the wheel finds something there.
const BEYOND: f32 = 120.0;

impl Transcript {
    /// The page in rows, made again when the words, the width or a note changed.
    fn rows(&mut self, page: &Arc<Page>, window: &Window, cx: &App) -> Rc<Rows> {
        let notes: Vec<f32> = (0..page.blocks.len())
            .map(|block| match page.blocks[block].words.is_empty() {
                true => self.note_height(&page.blocks[block], cx),
                false => 0.0,
            })
            .collect();
        let is_same = self
            .broken
            .page
            .as_ref()
            .is_some_and(|it| Arc::ptr_eq(it, page))
            && self.broken.width == self.width
            && self.broken.notes == notes;
        if !is_same {
            let widths = &mut self.widths;
            let measure = |text: &gpui::SharedString| match widths.get(text) {
                Some(width) => *width,
                None => {
                    let width = width_of(text, window);
                    widths.insert(text.clone(), width);
                    width
                }
            };
            let room = self.width - 2.0 * SIDE;
            let rows = Rows::new(page, room, |block| notes[block], measure);
            self.broken = Broken {
                page: Some(page.clone()),
                width: self.width,
                notes,
                rows: Rc::new(rows),
            };
        }
        self.broken.rows.clone()
    }

    pub(super) fn document(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page = self.page(cx);
        let rows = self.rows(&page, window, cx);
        let shown = f32::from(self.scroll.bounds().size.height);
        let shown = match shown > 0.0 {
            true => shown,
            false => f32::from(window.viewport_size().height),
        };
        let top = -f32::from(self.scroll.offset().y);
        let seen = rows.between(top - BEYOND, top + shown + BEYOND);
        let drawn: Vec<AnyElement> = seen
            .map(|index| self.row(&page, &rows, index, cx))
            .collect();
        let area = self.area.clone();
        let place = canvas(move |bounds, _, _| area.set(bounds), |_, (), _, _| ());
        let content = div()
            .relative()
            .w_full()
            .h(px(rows.height))
            .child(place.absolute().inset_0())
            .children(drawn);
        let is_focused = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let scrolled = div()
            .id("words")
            .role(Role::Document)
            .aria_label("Words of the timeline")
            .track_focus(&self.focus)
            .tab_index(0)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::let_go))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::let_go))
            .on_scroll(cx.listener(|this, _, _, _| {
                this.scrolled = Some(std::time::Instant::now());
            }))
            .on_key_down(cx.listener(Self::key))
            .child(content);
        let ring = is_focused.then(|| {
            div()
                .absolute()
                .inset_0()
                .border_2()
                .border_color(theme::ACCENT)
        });
        div()
            .relative()
            .size_full()
            .border_t_1()
            .border_color(theme::HAIRLINE)
            .child(scrolled)
            .children(ring)
            .child(Scrollbar::new("words-scrollbar", &self.scroll))
            .into_any_element()
    }

    fn row(
        &self,
        page: &Arc<Page>,
        rows: &Rc<Rows>,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = &rows.rows[index];
        let place = div()
            .absolute()
            .left(px(SIDE))
            .right(px(SIDE))
            .top(px(row.top))
            .h(px(row.height));
        match row.kind {
            Kind::Head => place
                .child(self.head(page, row.block, cx))
                .into_any_element(),
            Kind::Line => {
                let text = page.text(row.words.clone());
                let line = self.line(page, rows, row, cx);
                let drawn = canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| paint(&line, bounds.origin, window, cx),
                );
                place
                    .id(("line", row.words.start))
                    .role(Role::Paragraph)
                    .aria_label(text)
                    .cursor_pointer()
                    .child(drawn.size_full())
                    .into_any_element()
            }
            Kind::Note => place
                .id(("note", row.block))
                .child(self.note(&page.blocks[row.block], cx))
                .into_any_element(),
            Kind::After => place.into_any_element(),
        }
    }

    fn head(&self, page: &Page, index: usize, cx: &App) -> impl IntoElement + use<> {
        let block = &page.blocks[index];
        let fps = self.models.transport.read(cx).fps();
        let time = clock(block.start / fps);
        let track = block
            .track
            .clone()
            .map(|track| words(track, theme::SMALL, theme::TEXT_3).truncate());
        div()
            .id(("head", index))
            .role(Role::Heading)
            .aria_label(format!("{}, {time}", block.name))
            .size_full()
            .h(px(HEAD))
            .pt(px(8.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                words(block.name.clone(), theme::SMALL, theme::TEXT_2)
                    .font_weight(theme::MEDIUM)
                    .truncate()
                    .min_w_0(),
            )
            .children(track)
            .child(div().flex_1())
            .child(words(time, theme::SMALL, theme::TEXT_3).figures())
    }

    fn line(&self, page: &Arc<Page>, rows: &Rc<Rows>, row: &Row, cx: &App) -> Line {
        let model = self.models.words.read(cx);
        let picked = model.picked();
        let least = model.least_pause;
        let marks = row.words.clone().map(|place| {
            let word = &page.words[place];
            let (x, width) = rows.spots[place];
            Mark {
                text: word.text.clone(),
                x,
                width,
                is_picked: picked.contains(&place),
                goes_on: picked.contains(&place)
                    && picked.contains(&(place + 1))
                    && row.words.contains(&(place + 1)),
                is_spoken: self.spoken == Some(place),
                is_filler: word.filler == Some(FillerKind::Hesitation),
                may_be_filler: word.filler == Some(FillerKind::Maybe),
                pause: word.pause.map(|seconds| (seconds, seconds >= least)),
            }
        });
        Line(marks.collect())
    }

    fn word_under(&self, at: Point<Pixels>, is_near: bool) -> Option<usize> {
        let area = self.area.get();
        let (x, y) = (at.x - area.left() - px(SIDE), at.y - area.top());
        self.broken.rows.word_at(x.into(), y.into(), is_near)
    }

    fn press(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let model = self.models.words.clone();
        let Some(place) = self.word_under(event.position, false) else {
            model.update(cx, |model, cx| model.clear(cx));
            return;
        };
        self.is_dragging = true;
        let extends = event.modifiers.shift;
        model.update(cx, |model, cx| {
            model.pick(place, extends, cx);
            if !extends {
                model.go_to(place, cx);
            }
        });
    }

    fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.is_dragging {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.is_dragging = false;
            return;
        }
        let Some(place) = self.word_under(event.position, true) else {
            return;
        };
        let model = self.models.words.clone();
        if model.read(cx).moving_end() != Some(place) {
            model.update(cx, |model, cx| model.pick(place, true, cx));
            self.reveal(place);
        }
    }

    fn let_go(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_dragging = false;
    }

    /// The word a key goes to.
    fn step(&self, key: &str, page: &Page, cx: &App) -> Option<usize> {
        let last = page.words.len().checked_sub(1)?;
        let from = self.models.words.read(cx).moving_end();
        let Some(from) = from else {
            return Some(self.spoken.unwrap_or(0));
        };
        match key {
            "left" => Some(from.saturating_sub(1)),
            "right" => Some((from + 1).min(last)),
            "up" => self.broken.rows.beside(from, false),
            "down" => self.broken.rows.beside(from, true),
            "home" => Some(0),
            _ => Some(last),
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let held = &stroke.modifiers;
        let model = self.models.words.clone();
        match stroke.key.as_str() {
            "left" | "right" | "up" | "down" | "home" | "end"
                if !held.platform && !held.alt && !held.control =>
            {
                cx.stop_propagation();
                let page = self.page(cx);
                let Some(place) = self.step(&stroke.key, &page, cx) else {
                    return;
                };
                let extends = held.shift;
                model.update(cx, |model, cx| {
                    model.pick(place, extends, cx);
                    if !extends {
                        model.go_to(place, cx);
                    }
                });
                self.reveal(place);
            }
            "a" if held.platform => {
                cx.stop_propagation();
                model.update(cx, |model, cx| model.pick_all(cx));
            }
            "space" => {
                cx.stop_propagation();
                self.models
                    .transport
                    .update(cx, |transport, cx| transport.toggle(cx));
            }
            "backspace" | "delete" if model.read(cx).has_picked() && !held.modified() => {
                cx.stop_propagation();
                model.update(cx, |model, cx| model.cut_picked(window, cx));
            }
            "escape" if model.read(cx).has_picked() => {
                cx.stop_propagation();
                model.update(cx, |model, cx| model.clear(cx));
            }
            _ => {}
        }
    }

    /// The part of the window its words show in.
    pub fn in_sight(&self) -> Bounds<Pixels> {
        self.scroll.bounds()
    }

    /// Under the start of a word, in the window: the one with a number in an item, else in any item
    /// that plays the media, else the first one there.
    pub fn word_of(
        &self,
        item: Option<&str>,
        media: Option<&str>,
        number: Option<usize>,
        cx: &App,
    ) -> Option<(f32, f32)> {
        let page = self.page(cx);
        let plays = |block: &&Block| media.is_none_or(|media| block.media == media);
        let mut blocks = page.blocks.iter();
        let block = blocks
            .find(|block| Some(block.item.as_str()) == item)
            .or_else(|| page.blocks.iter().find(plays))?;
        let mut words = block.words.clone();
        let named = words.find(|place| Some(page.words[*place].index) == number);
        let place = named.or(block.words.clone().next())?;
        let rows = &self.broken.rows;
        let row = &rows.rows[rows.row_of(place)?];
        let (x, _) = rows.spots.get(place)?;
        let area = self.area.get();
        Some((
            f32::from(area.left()) + SIDE + x + 2.0,
            f32::from(area.top()) + row.top + row.height - 4.0,
        ))
    }

    /// Where a word is in the window, for the test driver.
    #[cfg(feature = "driver")]
    pub fn place_of(&self, word: usize) -> Option<(f32, f32)> {
        let rows = &self.broken.rows;
        let row = &rows.rows[rows.row_of(word)?];
        let area = self.area.get();
        let (x, width) = rows.spots[word];
        Some((
            f32::from(area.left()) + SIDE + x + width / 2.0,
            f32::from(area.top()) + row.top + LINE / 2.0,
        ))
    }

    #[cfg(feature = "driver")]
    pub fn spoken(&self) -> Option<usize> {
        self.spoken
    }
}

//! The elements of a graphic: their list, and the times and looks of the chosen one.

use std::sync::Arc;

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use serde_json::Value as Json;
use uncut_core::edit::graphic_frame;
use uncut_model::{GraphicElementEdit, JsonField as _, Object};
use uncut_script::{ElementKind, FoundElements, GraphicElement, element_span, item_frame_of};

use super::Inspector;
use super::rows::{Items, note, over, row};
use super::section::Section;
use super::typed::{ElementWords, Target};
use crate::elements::{Known, element_of};
use crate::parts::{Button, Look as _, NumberField, ring, words};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::element_rows::seek_into;
use crate::timeline::plan::{change_element, reset_element};
use crate::values::change;

const PLAIN_COLOUR: &str = "#ffffff";

/// The number of one field of an element, and how a typed number becomes that field.
struct Number {
    name: &'static str,
    field: &'static str,
    now: f64,
    shown: String,
    step: f64,
    range: (f64, f64),
    write: fn(f64) -> Json,
}

/// What it is without a change is no change.
fn unless(plain: f64, value: f64) -> Json {
    match value == plain {
        true => Json::Null,
        false => value.to_value(),
    }
}

fn time_field(name: &'static str, field: &'static str, seconds: f64) -> Number {
    Number {
        name,
        field,
        now: seconds,
        shown: format!("{seconds:.2} s"),
        step: 0.1,
        range: (0.0, f64::MAX),
        write: |seconds| seconds.to_value(),
    }
}

impl Items<'_> {
    fn edit_of(&self, key: &str) -> Option<&GraphicElementEdit> {
        self.item().elements.as_ref()?.get(key)
    }

    /// When an element comes and goes, in seconds of the film.
    fn seconds_of(&self, element: &GraphicElement) -> [f64; 2] {
        let span = element_span(element, self.edit_of(&element.key));
        span.map(|frame| {
            let shown = self.lead.start + item_frame_of(self.item(), frame);
            shown / self.board.fps
        })
    }

    fn element_row(&self, element: &GraphicElement, is_chosen: bool) -> AnyElement {
        let is_gone = self
            .edit_of(&element.key)
            .is_some_and(|edit| edit.hidden == Some(true));
        let [from, to] = self.seconds_of(element);
        let time = match is_gone {
            true => "Deleted".to_string(),
            false => format!("{from:.1} s"),
        };
        let colour = if is_gone { theme::TEXT_3 } else { theme::TEXT };
        let (models, item, key) = (
            self.models.clone(),
            self.item().id.clone(),
            element.key.clone(),
        );
        let fps = self.board.fps;
        div()
            .id(SharedString::from(format!("element-{}", element.key)))
            .role(Role::Button)
            .aria_label(format!("{}, {time}", element.name))
            .aria_selected(is_chosen)
            .tab_index(0)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .h(px(26.0))
            .mx(px(-6.0))
            .px(px(6.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .focus_visible(ring)
            .hover(|style| style.bg(theme::HOVER))
            .bg(if is_chosen {
                theme::ACTIVE
            } else {
                theme::CLEAR
            })
            .child(
                words(element.name.clone(), theme::SMALL, colour)
                    .min_w_0()
                    .truncate(),
            )
            .child(
                words(time, theme::SMALL, theme::TEXT_3)
                    .figures()
                    .flex_none(),
            )
            .on_click(move |_, _, cx| {
                models
                    .elements
                    .update(cx, |elements, cx| elements.choose(&item, Some(&key), cx));
                if !is_gone {
                    seek_into(&models, from * fps, to * fps, cx);
                }
            })
            .into_any_element()
    }

    fn element_number(
        &self,
        found: &Arc<FoundElements>,
        element: &GraphicElement,
        number: Number,
    ) -> AnyElement {
        let Number {
            name,
            field,
            now,
            shown,
            step,
            range,
            write,
        } = number;
        let (models, id) = (self.models.clone(), self.item().id.clone());
        let (found, key) = (found.clone(), element.key.clone());
        let is_time = matches!(field, "in" | "out");
        let own = SharedString::from(format!("element-{field}"));
        let control = NumberField::new(own, name, now, shown, move |to, window, cx| {
            let planned = |board: &Board, now: f64, _| {
                let clip = board
                    .clip(&id)
                    .ok_or("That item isn't in the project any more.")?;
                let frame = (now * board.fps).round() - clip.start;
                let value = match is_time {
                    true => graphic_frame(&clip.item, frame).to_value(),
                    false => write(now),
                };
                let set = Object::from_iter([(field.to_string(), value)]);
                change_element(board, &id, &found, &key, set, "Change")
            };
            change(&models, to, planned, window, cx);
        })
        .step(step)
        .range(range.0, range.1)
        .without_label()
        .width(72.0)
        .disabled(self.locked.clone());
        row(name, control)
    }

    fn numbers_of(&self, element: &GraphicElement) -> [Number; 6] {
        let edit = self.edit_of(&element.key);
        let of = |read: fn(&GraphicElementEdit) -> Option<f64>| edit.and_then(read);
        let [from, to] = self.seconds_of(element);
        let place = |name, field, now: f64| Number {
            name,
            field,
            now,
            shown: format!("{now:.0} px"),
            step: 1.0,
            range: (f64::MIN, f64::MAX),
            write: |to| unless(0.0, to.round()),
        };
        let percent = |name, field, now: f64, range| Number {
            name,
            field,
            now: now * 100.0,
            shown: format!("{:.0} %", now * 100.0),
            step: 1.0,
            range,
            write: |to| unless(1.0, to.round() / 100.0),
        };
        let scale = of(|edit| edit.scale).unwrap_or(1.0);
        let opacity = of(|edit| edit.opacity).unwrap_or(1.0);
        [
            time_field("In", "in", from),
            time_field("Out", "out", to),
            place("Move across", "x", of(|edit| edit.x).unwrap_or(0.0)),
            place("Move down", "y", of(|edit| edit.y).unwrap_or(0.0)),
            percent("Scale", "scale", scale, (1.0, 2000.0)),
            percent("Opacity", "opacity", opacity, (0.0, 100.0)),
        ]
    }

    fn element_colour(&self, found: &Arc<FoundElements>, element: &GraphicElement) -> AnyElement {
        let (own, wanted) = (element.key.clone(), element.key.clone());
        let found = found.clone();
        self.colour(
            "Colour",
            move |clip| {
                let edits = clip.item.elements.as_ref();
                let colour = edits.and_then(|edits| edits.get(&own)?.color.clone());
                colour.unwrap_or_else(|| PLAIN_COLOUR.to_string())
            },
            move |board, id, colour| {
                let set = Object::from_iter([("color".to_string(), colour.into())]);
                change_element(board, id, &found, &wanted, set, "Change")
            },
        )
    }

    fn element_buttons(&self, found: &Arc<FoundElements>, element: &GraphicElement) -> AnyElement {
        let edit = self.edit_of(&element.key);
        let is_gone = edit.is_some_and(|edit| edit.hidden == Some(true));
        let (all, key) = (found.clone(), element.key.clone());
        let hide = self.edit(move |board, id| {
            let set = Object::from_iter([("hidden".to_string(), true.into())]);
            change_element(board, id, &all, &key, set, "Delete")
        });
        let (all, key) = (found.clone(), element.key.clone());
        let reset = self.edit(move |board, id| reset_element(board, id, &all, &key));
        let gone = is_gone.then(|| "It is deleted already".to_string());
        let same = edit
            .is_none()
            .then(|| "It is as the graphic draws it".to_string());
        let delete = Button::secondary("delete-element", "Delete element")
            .size(theme::SMALL)
            .disabled(gone.or(self.locked.clone()))
            .on_press(move |_, window, cx| hide(window, cx));
        let reset = Button::secondary("reset-element", "Reset")
            .size(theme::SMALL)
            .disabled(same.or(self.locked.clone()))
            .on_press(move |_, window, cx| reset(window, cx));
        div()
            .flex()
            .gap(px(8.0))
            .pt(px(6.0))
            .child(delete)
            .child(reset)
            .into_any_element()
    }
}

impl Inspector {
    /// None for what has no script.
    pub(super) fn elements(
        &mut self,
        items: &Items,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Section> {
        if items.ids.len() != 1 {
            return Vec::new();
        }
        let elements = self.models.elements.read(cx);
        let known = elements.of(&items.board.project, items.item()).cloned();
        let chosen = elements.chosen(items.lead.id(), self.models.session.read(cx));
        let chosen = chosen.map(str::to_string);
        let alone = |text: String| vec![Section::new("Elements", vec![note(text)])];
        let found = match known {
            None => return Vec::new(),
            Some(Known::Reading) => return alone("Reading the graphic's elements".to_string()),
            Some(Known::Failed(why)) => {
                return alone(format!(
                    "Uncut couldn't read this graphic's elements, so it stays one block. {why}"
                ));
            }
            Some(Known::Here(found)) => found,
        };
        if found.elements.is_empty() {
            return alone(found.reason.unwrap_or_default().to_string());
        }
        let rows = found.elements.iter().map(|element| {
            let is_chosen = chosen.as_ref() == Some(&element.key);
            items.element_row(element, is_chosen)
        });
        let count = words(
            found.elements.len().to_string(),
            theme::SMALL,
            theme::TEXT_3,
        )
        .figures();
        let list = Section::new("Elements", rows.collect()).beside(count);
        let element = chosen.and_then(|key| element_of(&found, &key));
        let own = element.map(|element| self.element(items, &found, element, window, cx));
        std::iter::once(list).chain(own).collect()
    }

    fn element(
        &mut self,
        items: &Items,
        found: &Arc<FoundElements>,
        element: &GraphicElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Section {
        let source = match element.is_declared {
            true => "Times from the file",
            false => "Times measured from what it draws",
        };
        let mut rows = vec![note(source)];
        if let Some(text) = element.text.as_ref().filter(|_| element.is_plain) {
            let own = items.edit_of(&element.key);
            let own = own.and_then(|edit| edit.text.as_ref());
            let target = Target::Element(ElementWords {
                item: items.item().id.clone(),
                found: found.clone(),
                key: element.key.clone(),
            });
            let now = own.unwrap_or(text);
            let field = self.typed(target, "Element text".into(), now, window, cx);
            rows.push(over("Text", field));
        }
        if element.kind == ElementKind::Text {
            rows.push(items.element_colour(found, element));
        }
        let numbers = items.numbers_of(element).into_iter();
        rows.extend(numbers.map(|number| items.element_number(found, element, number)));
        rows.push(items.element_buttons(found, element));
        Section::new("Element", rows)
    }
}

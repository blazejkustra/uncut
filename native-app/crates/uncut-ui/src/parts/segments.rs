use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Bounds, ClickEvent, ElementId, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ParentElement as _, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
};

use super::{Look as _, Tip, ring};
use crate::theme;

type OnPick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Two to four short choices, one of them made.
#[derive(IntoElement)]
pub struct Segments {
    id: ElementId,
    name: SharedString,
    choices: Vec<(SharedString, SharedString)>,
    chosen: usize,
    on_pick: OnPick,
}

impl Segments {
    /// Each choice has its name and its key.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        choices: impl IntoIterator<Item = (SharedString, SharedString)>,
        chosen: usize,
        on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            choices: choices.into_iter().collect(),
            chosen,
            on_pick: Rc::new(on_pick),
        }
    }

    fn segment(&self, index: usize) -> impl IntoElement {
        let (name, key) = self.choices[index].clone();
        let is_chosen = index == self.chosen;
        let pick = self.on_pick.clone();
        let place = Rc::new(Cell::new(Bounds::default()));
        let placed = place.clone();
        let measure = canvas(move |bounds, _, _| placed.set(bounds), |_, _, _, _| ());
        div()
            .id(index)
            .relative()
            .role(Role::RadioButton)
            .aria_label(name.clone())
            .aria_toggled(is_chosen.into())
            .flex()
            .h(px(24.0))
            .px(px(12.0))
            .items_center()
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .text_color(theme::TEXT_2)
            .when(is_chosen, |it| {
                it.bg(theme::SEGMENT).text_color(theme::TEXT)
            })
            .when(!is_chosen, |it| {
                it.hover(|style| style.text_color(theme::TEXT))
            })
            .when(!key.is_empty(), |it| {
                it.tooltip(Tip::under(place, name.clone(), key, None))
                    .tooltip_show_delay(theme::TOOLTIP_AFTER)
            })
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_: &ClickEvent, window, cx| pick(index, window, cx))
            .child(measure.absolute().inset_0())
            .child(name)
    }
}

impl RenderOnce for Segments {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let segments: Vec<_> = (0..self.choices.len())
            .map(|index| self.segment(index).into_any_element())
            .collect();
        let (chosen, last, pick) = (self.chosen, self.choices.len() - 1, self.on_pick);
        div()
            .id(self.id)
            .role(Role::RadioGroup)
            .aria_label(self.name)
            .tab_index(0)
            .flex()
            .flex_none()
            .h(px(theme::CONTROL))
            .p(px(2.0))
            .rounded(theme::RADIUS_ROW)
            .bg(theme::RAISED)
            .type_size(theme::BODY)
            .font_weight(theme::MEDIUM)
            .focus_visible(ring)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let next = match event.keystroke.key.as_str() {
                    "left" => chosen.saturating_sub(1),
                    "right" => (chosen + 1).min(last),
                    _ => return,
                };
                cx.stop_propagation();
                pick(next, window, cx);
            })
            .children(segments)
    }
}

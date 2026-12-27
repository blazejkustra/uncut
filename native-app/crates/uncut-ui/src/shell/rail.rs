//! The row of the library's sections. They can be dragged into another order and hidden.

use gpui::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, Keystroke, MouseButton,
    ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};
use serde::{Deserialize, Serialize};

use super::notes::has_notes;
use crate::desk::{Models, Section};
use crate::layout::Panel;
use crate::parts::{Button, Entry, Item, Look as _, Popups, icon};
use crate::preferences::{prefer, preferences};
use crate::theme;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rail {
    /// Sections that aren't in it come after these, as usual.
    order: Vec<Section>,
    hidden: Vec<Section>,
}

impl Rail {
    fn all(&self) -> Vec<Section> {
        let mut all = self.order.clone();
        all.extend(Section::ALL.iter().filter(|it| !self.order.contains(it)));
        all
    }

    fn shown(&self) -> Vec<Section> {
        let mut shown = self.all();
        shown.retain(|it| !self.hidden.contains(it));
        shown
    }

    /// Moves a section to where another one is.
    fn bring(&mut self, section: Section, place: Section) {
        let mut all = self.all();
        let at = |all: &[Section], wanted| all.iter().position(|it| *it == wanted);
        if let (Some(from), Some(to)) = (at(&all, section), at(&all, place)) {
            all.remove(from);
            all.insert(to, section);
            self.order = all;
        }
    }

    fn toggle(&mut self, section: Section) {
        if self.hidden.contains(&section) {
            self.hidden.retain(|it| *it != section);
        } else if self.shown().len() > 1 {
            self.hidden.push(section);
        }
    }
}

#[derive(Clone, Copy)]
struct SectionDrag(Section);

impl Render for SectionDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .popover()
            .p(px(6.0))
            .rounded(theme::RADIUS_CONTROL)
            .child(icon(self.0.look().0, 16.0, theme::TEXT))
    }
}

fn menu(cx: &App) -> Vec<Entry> {
    let rail = &preferences(cx).rail;
    let is_last = rail.shown().len() == 1;
    let sections = rail.all().into_iter().map(|section| {
        let is_shown = !rail.hidden.contains(&section);
        let item = Item::new(section.look().1, move |_, cx| {
            prefer(cx, |it| it.rail.toggle(section));
        });
        let why = (is_shown && is_last).then_some("One section has to stay");
        Entry::from(item.checked(is_shown).disabled(why))
    });
    let reset = Item::new("Reset the sections", |_, cx| {
        prefer(cx, |it| it.rail = Rail::default());
    });
    let is_usual = (*rail == Rail::default()).then_some("They are as usual");
    let hint = Entry::Note("Drag a section to move it".into());
    let last = [Entry::Line, reset.disabled(is_usual).into(), hint];
    sections.chain(last).collect()
}

/// A hidden section that something else opened stays as long as it is open. Review notes come last,
/// in a project that has some.
fn tabs_now(models: &Models, cx: &App) -> Vec<Section> {
    let current = models.desk.read(cx).section;
    let rail = &preferences(cx).rail;
    let mut all = rail.all();
    all.retain(|it| *it == current || !rail.hidden.contains(it));
    if current == Section::Notes || has_notes(models, cx) {
        all.push(Section::Notes);
    }
    all
}

pub fn tabs(models: &Models, cx: &App) -> impl IntoElement + use<> {
    let current = models.desk.read(cx).section;
    let sections = tabs_now(models, cx);
    let gap = if sections.contains(&Section::Notes) {
        2.0
    } else {
        6.0
    };
    let tabs = sections.into_iter().enumerate();
    let tabs = tabs.map(|(index, section)| {
        let (icon, name) = section.look();
        let desk = models.desk.clone();
        let tab = Button::icon(name, icon, name)
            .key(format!("⌥{}", index + 1))
            .selected(section == current)
            .on_press(move |_, _, cx| {
                desk.update(cx, |desk, cx| desk.open_section(section, cx));
            });
        div()
            .id(("section", index))
            .rounded(theme::RADIUS_CONTROL)
            .on_drag(SectionDrag(section), |drag, _, _, cx| cx.new(|_| *drag))
            .drag_over::<SectionDrag>(|style, _, _, _| style.bg(theme::HOVER))
            .on_drop(move |drag: &SectionDrag, _, cx| {
                let moved = drag.0;
                prefer(cx, |it| it.rail.bring(moved, section));
            })
            .child(tab)
    });
    div()
        .id("sections")
        .role(Role::Toolbar)
        .aria_label("Library sections")
        .flex()
        .flex_none()
        .flex_wrap()
        .gap(px(gap))
        .px(px(12.0))
        .pt(px(8.0))
        .on_mouse_down(MouseButton::Right, |event, window, cx| {
            cx.stop_propagation();
            let entries = menu(cx);
            Popups::menu_of("Library sections", event.position, entries, window, cx);
        })
        .children(tabs)
}

/// ⌥1 opens the first section, and the library with it.
pub fn key(stroke: &Keystroke, models: &Models, window: &mut Window, cx: &mut App) -> bool {
    let held = &stroke.modifiers;
    if !held.alt || held.platform || held.control || held.shift {
        return false;
    }
    let number = stroke.key.parse::<usize>().ok();
    let tabs = tabs_now(models, cx);
    let section = number.and_then(|number| tabs.get(number.checked_sub(1)?).copied());
    let Some(section) = section else {
        return false;
    };
    let still = models.is_still(cx);
    models.desk.update(cx, |desk, cx| {
        desk.open_section(section, cx);
        if !desk.is_open(Panel::Library, window) {
            desk.toggle(Panel::Library, still, window, cx);
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_move_hide_and_one_always_stays() {
        let mut rail = Rail::default();
        rail.bring(Section::Record, Section::Media);
        assert_eq!(rail.all()[..2], [Section::Record, Section::Media]);
        rail.bring(Section::Record, Section::Transcript);
        assert_eq!(
            rail.all()[..3],
            [Section::Media, Section::Transcript, Section::Record]
        );
        for section in Section::ALL {
            rail.toggle(section);
        }
        assert_eq!(rail.shown().len(), 1);
        let text = serde_json::to_string(&rail).unwrap();
        assert_eq!(serde_json::from_str::<Rail>(&text).unwrap(), rail);
    }
}

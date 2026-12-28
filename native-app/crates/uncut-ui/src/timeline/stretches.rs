//! The marked stretches and the review notes on the ruler, each with its menu. A press on one
//! scrubs, as anywhere on the ruler.

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, Point, Render, Rgba, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_model::{Project, ReviewNote, Section, SectionState};

use super::geometry::Scale;
use super::ruler::RULER;
use crate::assets::Icon;
use crate::desk::Models;
use crate::menus::{On, note_menu, section_menu};
use crate::number::clock;
use crate::parts::{Entry, Popups, Tip, icon, ring, words};
use crate::shell::SHOT_GONE;
use crate::theme;

const PIN: f32 = 14.0;
/// A stretch shows its name from this width on.
const NAMED: f32 = 78.0;

pub fn ink(state: SectionState) -> Rgba {
    match state {
        SectionState::Locked => theme::TEXT_2,
        SectionState::Redo => theme::WARNING,
    }
}

pub struct Stretches {
    models: Models,
}

type Menu = fn(On, &Models, &App) -> Vec<Entry>;

impl Stretches {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.stage, |_, _, cx| cx.notify()).detach();
        Self { models }
    }

    fn with_menu(
        &self,
        element: Stateful<Div>,
        name: &'static str,
        on: On,
        menu: Menu,
    ) -> Stateful<Div> {
        let models = self.models.clone();
        let open = move |at: Point<Pixels>, window: &mut Window, cx: &mut App| {
            let here = On::here(&models, cx).at(at);
            let on = On {
                frame: on.frame,
                section: on.section.clone(),
                note: on.note.clone(),
                ..here
            };
            Popups::menu_of(name, at, menu(on, &models, cx), window, cx);
        };
        let by_key = open.clone();
        element
            .role(Role::Button)
            .tab_index(0)
            .focus_visible(ring)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                open(event.position, window, cx);
            })
            .on_click(move |event, window, cx| {
                if let ClickEvent::Keyboard(event) = event {
                    by_key(event.bounds.bottom_left(), window, cx);
                }
            })
    }

    fn section(&self, section: &Section, scale: &Scale, fps: f64) -> AnyElement {
        let (left, right) = (scale.x(section.start), scale.x(section.end));
        let width = (right - left).max(2.0);
        let ink = ink(section.state);
        let (sign, name, what) = match section.state {
            SectionState::Locked => (Icon::Lock, "Locked", "Nothing here can change"),
            SectionState::Redo => (Icon::Reset, "Redo", "To be made again"),
        };
        let why: SharedString = match section.note.as_deref().filter(|note| !note.is_empty()) {
            Some(note) => format!("{what}: {note}").into(),
            None => what.into(),
        };
        let (from, to) = (clock(section.start / fps), clock(section.end / fps));
        let tag = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(4.0))
            .bg(theme::PANEL)
            .child(icon(sign, 10.0, ink))
            .children((width > NAMED).then(|| words(name, theme::TINY, ink)));
        let bar = div()
            .id(SharedString::from(format!("section-{}", section.id)))
            .aria_label(format!("{name} from {from} to {to}"))
            .tooltip(Tip::view(name.into(), SharedString::default(), Some(why)))
            .absolute()
            .top_0()
            .left(px(left))
            .w(px(width))
            .h(px(RULER))
            .overflow_hidden()
            .flex()
            .items_center()
            .border_t_2()
            .border_color(ink)
            .bg(theme::faded(0xffffff, 0.05))
            .children((width > 22.0).then_some(tag));
        let on = On {
            frame: section.start,
            section: Some(section.id.clone()),
            ..On::default()
        };
        self.with_menu(bar, "Section", on, section_menu)
            .into_any_element()
    }

    fn pin(&self, note: &ReviewNote, scale: &Scale, fps: f64) -> AnyElement {
        let is_resolved = note.resolved == Some(true);
        let author = note.author.as_deref().filter(|author| !author.is_empty());
        let name: SharedString = author.unwrap_or("Note").to_string().into();
        let text = SharedString::from(note.text.clone());
        let time = clock(note.frame / fps);
        let state = match (is_resolved, note.lost.is_some()) {
            (true, _) => ", resolved",
            (false, true) => ", its shot is gone",
            (false, false) => "",
        };
        let about = match note.lost.is_some() {
            true => format!("{text}\n{SHOT_GONE}.").into(),
            false => text.clone(),
        };
        let pin = div()
            .id(SharedString::from(format!("note-{}", note.id)))
            .aria_label(format!("Note at {time}{state}: {text}"))
            .tooltip(Tip::view(name, time.into(), Some(about)))
            .absolute()
            .left(px(scale.x(note.frame) - PIN / 2.0))
            .top(px((RULER - PIN) / 2.0))
            .size(px(PIN))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::RADIUS_CLIP)
            .bg(theme::PANEL)
            .opacity(if is_resolved { 0.45 } else { 1.0 })
            .child(icon(Icon::Note, 12.0, theme::WARNING));
        let on = On {
            frame: note.frame,
            note: Some(note.id.clone()),
            ..On::default()
        };
        self.with_menu(pin, "Review note", on, note_menu)
            .into_any_element()
    }

    fn all(&self, project: &Project, fps: f64, cx: &App) -> Vec<AnyElement> {
        let stage = self.models.stage.read(cx);
        let (scale, width) = (stage.scale(), stage.width);
        let shows = |from: f64, to: f64| scale.x(to) > 0.0 && scale.x(from) < width;
        let sections = project.sections.iter().flatten();
        let sections = sections
            .filter(|section| shows(section.start, section.end))
            .map(|section| self.section(section, &scale, fps));
        let notes = project.review_notes.iter().flatten();
        let notes = notes
            .filter(|note| shows(note.frame, note.frame + 1.0))
            .map(|note| self.pin(note, &scale, fps));
        sections.chain(notes).collect()
    }
}

impl Render for Stretches {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let board = self.models.session.read(cx).kept_board();
        let shown = board.map(|board| self.all(&board.project, board.fps, cx));
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .children(shown.into_iter().flatten())
    }
}

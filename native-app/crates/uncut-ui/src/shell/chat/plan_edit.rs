//! The shots of the storyboard as fields: their words, their lengths and their order. The user changes
//! them while the agent works, and it follows.

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};

use super::PlanPage;
use super::plan::{has_pictures, shot};
use crate::agent::{Beat, EditedBeat, Order, Status};
use crate::assets::Icon;
use crate::parts::{Button, Look as _, TextField, bare_textarea, words};
use crate::theme;

const NEW_SHOT: f64 = 3.0;
const SHORTEST: f64 = 0.1;

pub struct Editing {
    /// The shots as they were when the fields opened. The agent may change its plan meanwhile.
    before: Vec<Beat>,
    rows: Vec<Row>,
    /// What should be different, in words.
    note: Entity<TextareaState>,
}

struct Row {
    /// Its place in the storyboard as it was.
    of: Option<usize>,
    title: Entity<InputState>,
    what: Entity<TextareaState>,
    seconds: Entity<InputState>,
}

fn words_field(
    hint: &'static str,
    value: &str,
    window: &mut Window,
    cx: &mut Context<PlanPage>,
) -> Entity<TextareaState> {
    let field = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(1, 6)
            .placeholder(hint)
            .default_value(value.to_string())
    });
    cx.subscribe(&field, |_, _, event, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
    .detach();
    field
}

/// Starts where the words of a line field start.
pub(super) fn textarea(
    field: &Entity<TextareaState>,
    name: &'static str,
) -> impl IntoElement + use<> {
    let field = bare_textarea(name, field, theme::BODY);
    div()
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::RAISED)
        .px(px(1.0))
        .type_size(theme::BODY)
        .child(field)
}

impl Row {
    fn new(
        of: Option<usize>,
        (title, what, seconds): (&str, &str, f64),
        window: &mut Window,
        cx: &mut Context<PlanPage>,
    ) -> Self {
        let mut line = |value: String, hint: &'static str| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
            });
            cx.subscribe(&input, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            input
        };
        let title = line(title.to_string(), "Name of the shot");
        let seconds = line(format!("{}", tenths(seconds)), "3");
        let what = words_field("What it shows, and why", what, window, cx);
        Self {
            of,
            title,
            what,
            seconds,
        }
    }

    fn length(&self, cx: &App) -> Option<f64> {
        let written = self.seconds.read(cx).value().replace(',', ".");
        let written = written.trim().trim_end_matches('s').trim();
        written.parse().ok().filter(|it: &f64| *it >= SHORTEST)
    }
}

impl Editing {
    pub fn new(before: Vec<Beat>, window: &mut Window, cx: &mut Context<PlanPage>) -> Self {
        let rows = before.iter().enumerate().map(|(place, beat)| {
            let said = (
                beat.title.as_str(),
                beat.what.as_str(),
                beat.end - beat.start,
            );
            Row::new(Some(place), said, window, cx)
        });
        let rows = rows.collect();
        let note = words_field("What should be different", "", window, cx);
        Self { before, rows, note }
    }

    /// The shots one after another.
    fn rows(&self, cx: &App) -> Vec<EditedBeat> {
        let before = &self.before;
        let mut at = before.first().map_or(0.0, |beat| beat.start);
        let beats = self.rows.iter().map(|row| {
            let old = row.of.and_then(|place| before.get(place));
            let length = row.length(cx).or(old.map(|old| old.end - old.start));
            let start = at;
            at = tenths(start + length.unwrap_or(NEW_SHOT));
            EditedBeat {
                of: old.cloned(),
                start,
                end: at,
                title: row.title.read(cx).value().trim().to_string(),
                what: row.what.read(cx).value().trim().to_string(),
            }
        });
        beats.collect()
    }

    /// The same, or None while they are as they were.
    pub fn beats(&self, cx: &App) -> Option<Vec<EditedBeat>> {
        let (before, beats) = (&self.before, self.rows(cx));
        let is_same = beats.len() == before.len()
            && beats.iter().zip(before).all(|(new, old)| {
                let is_as_long = tenths(new.end - new.start) == tenths(old.end - old.start);
                new.of.as_ref() == Some(old)
                    && is_as_long
                    && new.title == old.title.trim()
                    && new.what == old.what.trim()
            });
        (!is_same && !beats.is_empty()).then_some(beats)
    }
}

fn tenths(seconds: f64) -> f64 {
    (seconds * 10.0).round() / 10.0
}

impl PlanPage {
    fn change_rows(&mut self, change: impl FnOnce(&mut Vec<Row>), cx: &mut Context<Self>) {
        if let Some(editing) = &mut self.draft.shots {
            change(&mut editing.rows);
        }
        cx.notify();
    }

    fn row_button(
        &self,
        (id, icon, name): (&'static str, Icon, &'static str),
        cx: &mut Context<Self>,
        change: impl Fn(&mut Vec<Row>) + 'static,
    ) -> Button {
        let page = cx.entity();
        let change = std::rc::Rc::new(change);
        Button::icon(id, icon, name)
            .icon_size(14.0)
            .height(theme::DENSE)
            .on_press(move |_, _, cx| {
                let change = change.clone();
                page.update(cx, |page, cx| page.change_rows(|rows| change(rows), cx));
            })
    }

    fn editable(
        &self,
        place: usize,
        row: &Row,
        beats: &[Beat],
        many: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let old = row.of.and_then(|place| beats.get(place));
        let has_pictures = has_pictures(&self.models, beats, cx);
        let picture = has_pictures.then(|| shot(&self.models, old, cx));
        let up = self
            .row_button(
                ("shot-up", Icon::ArrowUp, "Move the shot up"),
                cx,
                move |rows| {
                    rows.swap(place - 1, place);
                },
            )
            .disabled((place == 0).then_some("This is the first shot"));
        let down = self
            .row_button(
                ("shot-down", Icon::ArrowDown, "Move the shot down"),
                cx,
                move |rows| rows.swap(place, place + 1),
            )
            .disabled((place + 1 == many).then_some("This is the last shot"));
        let remove = self
            .row_button(
                ("shot-out", Icon::Trash, "Remove the shot"),
                cx,
                move |rows| {
                    rows.remove(place);
                },
            )
            .disabled((many == 1).then_some("A film needs a shot"));
        let is_wrong = row.length(cx).is_none();
        let seconds = TextField::new("Length in seconds", &row.seconds)
            .error(is_wrong.then(|| "Seconds".into()));
        let top = div()
            .flex()
            .items_start()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(TextField::new("Name of the shot", &row.title)),
            )
            .child(div().w(px(64.0)).flex_none().child(seconds))
            .child(
                words("s", theme::BODY, theme::TEXT_3)
                    .pt(px(5.0))
                    .flex_none(),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(theme::CONTROL))
                    .child(up)
                    .child(down)
                    .child(remove),
            );
        let what = textarea(&row.what, "What the shot shows");
        div()
            .id(("edited-shot", place))
            .role(Role::ListItem)
            .aria_label(format!("Shot {}", place + 1))
            .flex()
            .gap(px(16.0))
            .p(px(8.0))
            .children(picture)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.0))
                    .child(top)
                    .child(what),
            )
            .into_any_element()
    }

    pub(super) fn edited_rows(&self, editing: &Editing, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let beats = &editing.before;
        let many = editing.rows.len();
        let rows = editing.rows.iter().enumerate();
        let rows = rows.map(|(place, row)| self.editable(place, row, beats, many, cx));
        let mut rows: Vec<_> = rows.collect();
        let page = cx.entity();
        let add = Button::quiet("add-shot", "Add a shot")
            .with_icon(Icon::Plus)
            .on_press(move |_, window, cx| {
                page.update(cx, |page, cx| {
                    let row = Row::new(None, ("", "", NEW_SHOT), window, cx);
                    page.change_rows(|rows| rows.push(row), cx);
                });
            });
        rows.push(div().flex().child(add).into_any_element());
        rows
    }

    /// The words about the whole storyboard, and the way to the agent.
    pub(super) fn saving(&self, editing: &Editing, cx: &mut Context<Self>) -> AnyElement {
        let agents = &self.models.talk.read(cx).state().agents;
        let is_working = agents.iter().any(|agent| agent.status != Status::Idle);
        let when = match is_working {
            true => "The agent gets it while it works.",
            false => "The agent reads it with your next message.",
        };
        let is_same =
            editing.beats(cx).is_none() && editing.note.read(cx).value().trim().is_empty();
        let page = cx.entity();
        let cancel = Button::secondary("cancel-shots", "Cancel").on_press({
            let page = page.clone();
            move |_, _, cx| page.update(cx, Self::close_shots)
        });
        let save = Button::primary("save-shots", "Save the shots")
            .disabled(is_same.then_some("Change a shot or say what should be different first"))
            .on_press(move |_, _, cx| page.update(cx, Self::save_shots));
        div()
            .mt(px(12.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(textarea(&editing.note, "What should be different"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(words(when, theme::SMALL, theme::TEXT_3).flex_1())
                    .child(cancel)
                    .child(save),
            )
            .into_any_element()
    }

    fn save_shots(&mut self, cx: &mut Context<Self>) {
        if let Some(editing) = &self.draft.shots {
            let is_behind = self.is_behind(cx);
            let note = editing.note.read(cx).value().trim().to_string();
            self.models.talk.read(cx).order(Order::Storyboard {
                beats: match is_behind {
                    true => Some(editing.rows(cx)),
                    false => editing.beats(cx),
                },
                note: (!note.is_empty()).then_some(note),
            });
        }
        self.close_shots(cx);
    }

    fn close_shots(&mut self, cx: &mut Context<Self>) {
        self.draft.shots = None;
        self.end_draft(cx);
    }
}

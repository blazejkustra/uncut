//! The shots of a storyboard that waits for a yes, as fields: their words, their lengths and their
//! order.

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};

use super::PlanPage;
use super::plan::{picture_of, still};
use crate::agent::{Beat, EditedBeat};
use crate::assets::Icon;
use crate::parts::{Button, Look as _, TextField, words};
use crate::theme;

const NEW_SHOT: f64 = 3.0;
const SHORTEST: f64 = 0.1;

pub struct Editing {
    pub request: String,
    rows: Vec<Row>,
}

struct Row {
    /// Its place in the storyboard the agent proposed.
    of: Option<usize>,
    title: Entity<InputState>,
    what: Entity<TextareaState>,
    seconds: Entity<InputState>,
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
            cx.subscribe(&input, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.tell_edits(cx);
                }
            })
            .detach();
            input
        };
        let title = line(title.to_string(), "Name of the shot");
        let seconds = line(format!("{}", tenths(seconds)), "3");
        let what = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .placeholder("What it shows, and why")
                .default_value(what.to_string())
        });
        cx.subscribe(&what, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.tell_edits(cx);
            }
        })
        .detach();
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
    pub fn new(
        request: String,
        beats: &[Beat],
        window: &mut Window,
        cx: &mut Context<PlanPage>,
    ) -> Self {
        let rows = beats.iter().enumerate().map(|(place, beat)| {
            let said = (
                beat.title.as_str(),
                beat.what.as_str(),
                beat.end - beat.start,
            );
            Row::new(Some(place), said, window, cx)
        });
        Self {
            request,
            rows: rows.collect(),
        }
    }

    /// The shots one after another, or None while they are as they were proposed.
    pub fn beats(&self, before: &[Beat], cx: &App) -> Option<Vec<EditedBeat>> {
        let mut at = before.first().map_or(0.0, |beat| beat.start);
        let beats = self.rows.iter().map(|row| {
            let old = row.of.and_then(|place| before.get(place));
            let length = row.length(cx).or(old.map(|old| old.end - old.start));
            let start = at;
            at = tenths(start + length.unwrap_or(NEW_SHOT));
            EditedBeat {
                of: row.of,
                start,
                end: at,
                title: row.title.read(cx).value().trim().to_string(),
                what: row.what.read(cx).value().trim().to_string(),
            }
        });
        let beats: Vec<_> = beats.collect();
        let is_same = beats.len() == before.len()
            && beats
                .iter()
                .zip(before)
                .enumerate()
                .all(|(place, (new, old))| {
                    let is_as_long = tenths(new.end - new.start) == tenths(old.end - old.start);
                    new.of == Some(place)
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
    /// The dock's Approve takes what is written here along.
    fn tell_edits(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else { return };
        let Some(plan) = self.models.talk.read(cx).state().plan.clone() else {
            return;
        };
        let beats = editing.beats(&plan.beats, cx);
        let request = editing.request.clone();
        self.models.talk.update(cx, |talk, cx| {
            talk.set_plan_edit(beats.map(|beats| (request, beats)), cx);
        });
        cx.notify();
    }

    fn change_rows(&mut self, change: impl FnOnce(&mut Vec<Row>), cx: &mut Context<Self>) {
        if let Some(editing) = &mut self.editing {
            change(&mut editing.rows);
        }
        self.tell_edits(cx);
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
        let picture = old.and_then(|beat| picture_of(&self.models, beat, cx));
        let picture = picture.map(|it| still(&self.models, &it, (128.0, 72.0), cx));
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
            .child(div().flex().flex_none().child(up).child(down).child(remove));
        let what = Textarea::new(&row.what)
            .appearance(false)
            .bordered(false)
            .aria_label("What the shot shows");
        let what = div()
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::RAISED)
            .px(px(4.0))
            .py(px(2.0))
            .type_size(theme::BODY)
            .child(what);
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

    pub(super) fn edited_rows(&self, beats: &[Beat], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(editing) = &self.editing else {
            return Vec::new();
        };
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

    /// How long the film is as edited.
    pub(super) fn edited_length(&self, beats: &[Beat], cx: &App) -> Option<f64> {
        let edited = self.editing.as_ref()?.beats(beats, cx)?;
        Some(edited.last()?.end)
    }
}

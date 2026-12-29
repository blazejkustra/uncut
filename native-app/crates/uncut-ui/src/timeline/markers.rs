//! The strip over the ruler with the named markers and the scenes. It shows only in a project that
//! has some.

use gpui::{
    AnyElement, App, Bounds, Context, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
};
use uncut_model::{Marker, Project, Scene};

use super::board::Board;
use super::geometry::Scale;
use super::plan::{
    Planned, add_marker, add_scene, markers, move_marker, remove_marker, remove_scene,
    rename_marker, rename_scene, scenes,
};
use crate::desk::Models;
use crate::menus::ask_word;
use crate::number::clock;
use crate::parts::{Entry, Item, Popups, Tip, go_home, words};
use crate::theme;

pub const MARKS: f32 = 20.0;
/// A press that moves less than this is a click.
const SLACK: f32 = 3.0;
const UNNAMED: &str = "Marker";

pub fn has_marks(project: &Project) -> bool {
    !markers(project).is_empty() || !scenes(project).is_empty()
}

struct Held {
    index: usize,
    from: Pixels,
    /// Where it is now, once it moved.
    frame: Option<f64>,
}

pub struct MarkStrip {
    models: Models,
    held: Option<Held>,
}

fn name_of(marker: &Marker) -> SharedString {
    let label = marker.label.as_deref().filter(|label| !label.is_empty());
    label.unwrap_or(UNNAMED).to_string().into()
}

fn edit(models: &Models, plan: impl FnOnce(&Board) -> Planned, window: &mut Window, cx: &mut App) {
    models.session.update(cx, |session, cx| {
        if let Some(board) = session.kept_board() {
            session.edit(plan(&board), window, cx);
        }
    });
}

/// An entry that asks for a name first.
fn named(
    entry: &'static str,
    now: String,
    at: Point<Pixels>,
    models: &Models,
    plan: impl Fn(&Board, &str) -> Planned + Clone + 'static,
) -> Entry {
    let models = models.clone();
    Item::new(entry, move |window, cx| {
        let (models, plan) = (models.clone(), plan.clone());
        let done = move |text: &str, window: &mut Window, cx: &mut App| {
            edit(&models, |board| plan(board, text), window, cx);
        };
        ask_word("Name", now.clone(), at, done, window, cx);
    })
    .into()
}

/// What the menu of the ruler offers for a frame and for In to Out.
pub fn mark_entries(
    models: &Models,
    frame: f64,
    marked: Option<(f64, f64)>,
    at: Point<Pixels>,
) -> Vec<Entry> {
    let marker = {
        let models = models.clone();
        Item::new("Add a marker", move |window, cx| {
            edit(&models, |board| add_marker(board, frame, ""), window, cx);
        })
    };
    let with_name = named(
        "Add a named marker…",
        String::new(),
        at,
        models,
        move |board, name| add_marker(board, frame, name),
    );
    let mut entries = vec![marker.into(), with_name];
    if let Some(span) = marked {
        let plan = move |board: &Board, name: &str| add_scene(board, span, name);
        let scene = named("Make In to Out a scene…", String::new(), at, models, plan);
        entries.push(scene);
    }
    entries
}

fn marker_menu(models: &Models, index: usize, marker: &Marker, at: Point<Pixels>) -> Vec<Entry> {
    let now = marker.label.clone().unwrap_or_default();
    let plan = move |board: &Board, name: &str| rename_marker(board, index, name);
    let rename = named("Rename…", now, at, models, plan);
    let models = models.clone();
    let remove = Item::new("Remove", move |window, cx| {
        edit(&models, |board| remove_marker(board, index), window, cx);
    });
    vec![rename, remove.into()]
}

fn scene_menu(models: &Models, scene: &Scene, at: Point<Pixels>) -> Vec<Entry> {
    let id = scene.id.clone();
    let plan = move |board: &Board, name: &str| rename_scene(board, &id, name);
    let rename = named("Rename…", scene.name.clone(), at, models, plan);
    let (marked, span) = (models.stage.clone(), (scene.start, scene.end));
    let marks = Item::new("Mark In to Out", move |_, cx| {
        marked.update(cx, |stage, cx| {
            stage.set_marks(Some(span.0), Some(span.1), cx);
        });
    });
    let (models, id) = (models.clone(), scene.id.clone());
    let remove = Item::new("Remove", move |window, cx| {
        edit(&models, |board| remove_scene(board, &id), window, cx);
    });
    vec![rename, marks.into(), Entry::Line, remove.into()]
}

impl MarkStrip {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.stage, |_, _, cx| cx.notify()).detach();
        Self { models, held: None }
    }

    fn seek(&self, frame: f64, cx: &mut Context<Self>) {
        self.models
            .transport
            .update(cx, |transport, cx| transport.seek(frame, cx));
    }

    fn scene(&self, scene: &Scene, scale: &Scale, fps: f64, cx: &mut Context<Self>) -> AnyElement {
        let (left, right) = (scale.x(scene.start), scale.x(scene.end));
        let name = SharedString::from(scene.name.clone());
        let times = format!("{} to {}", clock(scene.start / fps), clock(scene.end / fps));
        let start = scene.start;
        let (models, menu_of) = (self.models.clone(), scene.clone());
        div()
            .id(SharedString::from(format!("scene-{}", scene.id)))
            .role(Role::Button)
            .aria_label(format!("Scene {name}, {times}"))
            .tooltip(Tip::view(name.clone(), times.into(), None))
            .absolute()
            .top(px(2.0))
            .left(px(left + 0.5))
            .w(px((right - left - 1.0).max(2.0)))
            .h(px(MARKS - 4.0))
            .px(px(6.0))
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded(theme::RADIUS_CLIP)
            .bg(theme::faded(0xffffff, 0.09))
            .hover(|it| it.bg(theme::faded(0xffffff, 0.14)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.seek(start, cx)))
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                let entries = scene_menu(&models, &menu_of, event.position);
                Popups::menu_of("Scene", event.position, entries, window, cx);
            })
            .child(words(name, theme::TINY, theme::TEXT_2).truncate())
            .into_any_element()
    }

    fn marker(
        &self,
        (index, marker): (usize, &Marker),
        room: f32,
        x: f32,
        fps: f64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = name_of(marker);
        let time = clock(marker.frame / fps);
        let (models, menu_of) = (self.models.clone(), marker.clone());
        let label = (room > 28.0 && marker.label.is_some()).then(|| {
            words(name.clone(), theme::TINY, theme::TEXT)
                .max_w(px((room - 14.0).max(0.0)))
                .truncate()
        });
        let flag = div()
            .flex_none()
            .w(px(7.0))
            .h(px(9.0))
            .rounded_r(px(2.0))
            .bg(theme::ACCENT);
        div()
            .id(("marker", index))
            .role(Role::Button)
            .aria_label(format!("{name} at {time}"))
            .tooltip(Tip::view(name.clone(), time.into(), None))
            .absolute()
            .top(px(4.0))
            .bottom_0()
            .left(px(x))
            .flex()
            .items_start()
            .gap(px(4.0))
            .border_l_1()
            .border_color(theme::ACCENT)
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    go_home(window, cx);
                    this.held = Some(Held {
                        index,
                        from: event.position.x,
                        frame: None,
                    });
                    cx.notify();
                }),
            )
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                let entries = marker_menu(&models, index, &menu_of, event.position);
                Popups::menu_of("Marker", event.position, entries, window, cx);
            })
            .child(flag)
            .children(label)
            .into_any_element()
    }

    fn drag(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let scale = self.models.stage.read(cx).scale();
        let board = self.models.session.read(cx).kept_board();
        let Some((held, board)) = self.held.as_mut().zip(board) else {
            return;
        };
        let by = f32::from(x - held.from);
        let marker = markers(&board.project).get(held.index);
        if let Some(marker) = marker.filter(|_| held.frame.is_some() || by.abs() > SLACK) {
            let to = marker.frame + scale.frames(by);
            held.frame = Some(to.round().clamp(0.0, board.end));
            cx.notify();
        }
    }

    fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(held) = self.held.take() else { return };
        cx.notify();
        if let Some(frame) = held.frame {
            let plan = |board: &Board| move_marker(board, held.index, frame);
            edit(&self.models, plan, window, cx);
            return;
        }
        let board = self.models.session.read(cx).kept_board();
        let marker = board.and_then(|board| Some(markers(&board.project).get(held.index)?.frame));
        if let Some(frame) = marker {
            self.seek(frame, cx);
        }
    }

    /// Follows the pointer everywhere while a marker is held.
    fn follow(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        canvas(
            |_, _, _| (),
            move |_: Bounds<Pixels>, (), window, _| {
                let view = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        view.update(cx, |this, cx| this.drag(event.position.x, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase.capture() {
                        this.update(cx, |this, cx| this.release(window, cx));
                    }
                });
            },
        )
        .absolute()
    }

    fn all(&self, board: &Board, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let stage = self.models.stage.read(cx);
        let (scale, width) = (stage.scale(), stage.width);
        let shows = |from: f64, to: f64| scale.x(to) > -200.0 && scale.x(from) < width;
        let project = &board.project;
        let scenes = scenes(project).iter();
        let scenes = scenes.filter(|scene| shows(scene.start, scene.end));
        let mut shown: Vec<_> = scenes
            .map(|scene| self.scene(scene, &scale, board.fps, cx))
            .collect();
        let all = markers(project);
        for (index, marker) in all.iter().enumerate() {
            if !shows(marker.frame, marker.frame) {
                continue;
            }
            let held = self.held.as_ref().filter(|held| held.index == index);
            let frame = held.and_then(|held| held.frame).unwrap_or(marker.frame);
            let x = scale.x(frame);
            let next = all.get(index + 1).map_or(f32::MAX, |it| scale.x(it.frame));
            let room = (next - x).clamp(0.0, 180.0);
            shown.push(self.marker((index, marker), room, x, board.fps, cx));
        }
        shown
    }
}

impl Render for MarkStrip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let board = self.models.session.read(cx).kept_board();
        let shown = board.map(|board| self.all(&board, cx)).unwrap_or_default();
        let follows = self.held.is_some().then(|| self.follow(cx));
        div()
            .id("marks")
            .role(Role::Group)
            .aria_label("Markers and scenes")
            .relative()
            .size_full()
            .overflow_hidden()
            .children(shown)
            .children(follows)
    }
}

//! The agents on the timeline: where each one works, and for a moment what it changed.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, BorderStyle, Bounds, Context, DispatchPhase, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, PathBuilder,
    Pixels, Point, Render, Rgba, Role, ScrollEvent, StatefulInteractiveElement as _,
    Styled as _, Window, canvas, div, fill, outline, point, px, size,
};
use uncut_model::Id;

use super::board::Board;
use super::geometry::{Rows, Scale, clip_box};
use crate::agent::{Glide, Part, Status, Whereabouts};
use crate::assets::Icon;
use crate::desk::Models;
use crate::menus::Ask;
use crate::parts::{Look as _, icon};
use crate::theme;

const SHOWS_CHANGE_FOR: Duration = Duration::from_secs(1);
/// Following waits this long after the user touched the timeline.
const RESTS_AFTER_TOUCH: Duration = Duration::from_secs(3);
/// How far from an edge a pointer stays that points out of view.
const INSIDE: f32 = 10.0;
/// Over the lanes, for what is about a time and no lane.
const TOP: f32 = 8.0;
/// Nearer to the right edge the name goes to the pointer's left.
const NAME_ROOM: f32 = 130.0;
const MOST_UNMATCHED: usize = 8;

type Spot = (f32, f32);

#[derive(Default)]
struct Pointer {
    glide: Glide,
    place: Option<Whereabouts>,
    from: Option<Spot>,
    shown: Option<Spot>,
}

struct Change {
    ids: Vec<Id>,
    agent: usize,
}

struct Seen {
    dir: String,
    revision: u64,
    board: Arc<Board>,
}

pub struct Pointers {
    models: Models,
    pointers: HashMap<String, Pointer>,
    changes: Vec<Change>,
    /// What revisions changed that no agent has claimed yet.
    unmatched: Vec<(u64, Vec<Id>)>,
    seen: Option<Seen>,
    touched: Option<Instant>,
    is_pressed: bool,
}

/// How the lanes lie now.
struct Lay {
    board: Arc<Board>,
    rows: Rows,
    scale: Scale,
    down: f32,
    room: (f32, f32),
}

impl Pointers {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.talk, |this, _, cx| {
            this.take_stops(cx);
            this.show_changes(cx);
        })
        .detach();
        cx.observe(&models.session, |this, _, cx| {
            this.note_changes(cx);
            this.show_changes(cx);
            this.redraw(cx);
        })
        .detach();
        cx.observe(&models.stage, |this, _, cx| this.redraw(cx))
            .detach();
        Self {
            models,
            pointers: HashMap::new(),
            changes: Vec::new(),
            unmatched: Vec::new(),
            seen: None,
            touched: None,
            is_pressed: false,
        }
    }

    fn redraw(&self, cx: &mut Context<Self>) {
        if !self.pointers.is_empty() || !self.changes.is_empty() {
            cx.notify();
        }
    }

    fn take_stops(&mut self, cx: &mut Context<Self>) {
        let state = self.models.talk.read(cx).state().clone();
        let working = state.agents.iter().filter(|it| it.status != Status::Idle);
        let working: Vec<_> = working.collect();
        let count = self.pointers.len();
        self.pointers
            .retain(|id, _| working.iter().any(|agent| agent.id == *id));
        if self.pointers.len() != count {
            cx.notify();
        }
        let now = Instant::now();
        for agent in working {
            let pointer = self.pointers.entry(agent.id.clone()).or_default();
            pointer.glide.take(&agent.hand.stops, now);
        }
        self.go_on(cx);
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        let (now, jumps) = (Instant::now(), cx.reduce_motion());
        let mut goes_to = None;
        for pointer in self.pointers.values_mut() {
            if !pointer.glide.go_on(now, jumps) {
                continue;
            }
            pointer.from = pointer.shown;
            let at = pointer.glide.leg.as_ref().map(|leg| leg.stop.at.clone());
            if at != Some(Whereabouts::Same) {
                pointer.place = at;
            }
            goes_to = pointer.place.clone();
            cx.notify();
        }
        if let Some(place) = goes_to {
            self.follow(&place, cx);
        }
        let next = self.pointers.values().filter_map(|it| it.glide.next());
        if let Some(next) = next.min() {
            self.wake_at(next, |this, cx| this.go_on(cx), cx);
        }
    }

    fn wake_at(
        &self,
        when: Instant,
        then: fn(&mut Self, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        let wait = when.saturating_duration_since(Instant::now());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, then).ok();
        })
        .detach();
    }

    fn follow(&self, place: &Whereabouts, cx: &mut Context<Self>) {
        let rests = self
            .touched
            .is_some_and(|touched| touched.elapsed() < RESTS_AFTER_TOUCH);
        if rests || !self.models.talk.read(cx).follows {
            return;
        }
        let Some(lay) = self.lay(cx) else { return };
        let Some((x, y)) = lay.spot(place) else {
            return;
        };
        let frame = lay.scale.frame(x);
        let (height, lanes) = (lay.room.1, lay.rows.total());
        self.models.stage.update(cx, |stage, cx| {
            stage.reveal(frame, cx);
            if !(0.0..=height).contains(&y) {
                stage.scroll_by(0.0, y - height / 2.0, lanes, cx);
            }
        });
    }

    fn lay(&self, cx: &App) -> Option<Lay> {
        let board = self.models.session.read(cx).board()?;
        let stage = self.models.stage.read(cx);
        Some(Lay {
            rows: stage.rows(&board),
            board,
            scale: stage.scale(),
            down: stage.scroll_y,
            room: (stage.width, stage.height),
        })
    }

    fn note_changes(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.models.session.read(cx).open() else {
            self.seen = None;
            return;
        };
        let now = Seen {
            dir: open.snapshot.dir.clone(),
            revision: open.snapshot.revision,
            board: open.board.clone(),
        };
        let before = self.seen.replace(now);
        let now = self.seen.as_ref().filter(|now| {
            let before = before.as_ref();
            before.is_some_and(|it| it.dir == now.dir && it.revision != now.revision)
        });
        let Some((now, before)) = now.zip(before.as_ref()) else {
            return;
        };
        let ids = changed(&before.board, &now.board);
        self.unmatched.push((now.revision, ids));
        let too_many = self.unmatched.len().saturating_sub(MOST_UNMATCHED);
        self.unmatched.drain(..too_many);
    }

    fn show_changes(&mut self, cx: &mut Context<Self>) {
        let state = self.models.talk.read(cx).state().clone();
        let count = self.changes.len();
        for (place, agent) in state.agents.iter().enumerate() {
            let is_its =
                |(revision, _): &mut (u64, Vec<Id>)| agent.hand.revisions.contains(revision);
            let its = self.unmatched.extract_if(.., is_its);
            self.changes
                .extend(its.map(|(_, ids)| Change { ids, agent: place }));
        }
        let added = self.changes.len() - count;
        if added == 0 {
            return;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWS_CHANGE_FOR).await;
            this.update(cx, |this, cx| {
                this.changes.drain(..added);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show_agent(&self, id: &str, cx: &mut Context<Self>) {
        self.models.talk.update(cx, |talk, cx| talk.show(id, cx));
        self.models
            .desk
            .update(cx, |_, cx| cx.emit(Ask::WriteMessage));
    }

    /// Outlines of what was changed, and what the pointer does around here.
    fn ground(&self, lay: &Lay, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let boxes: Vec<(Bounds<Pixels>, Rgba)> = self
            .changes
            .iter()
            .flat_map(|change| {
                let ink = theme::agent(change.agent);
                change
                    .ids
                    .iter()
                    .filter_map(move |id| Some((lay.bounds_of(id)?, ink)))
            })
            .collect();
        let this = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |area, (), window, _| {
                for (bounds, ink) in &boxes {
                    let bounds = *bounds + area.origin;
                    let ring = outline(bounds, *ink, BorderStyle::Solid);
                    window.paint_quad(ring.border_widths(px(2.0)).corner_radii(px(4.0)));
                }
                let (pressed, let_go, scrolled) = (this.clone(), this.clone(), this);
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble && area.contains(&event.position) {
                        pressed.update(cx, |this, cx| this.press(true, cx)).ok();
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let_go.update(cx, |this, cx| this.press(false, cx)).ok();
                    }
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && area.contains(&event.position) {
                        scrolled
                            .update(cx, |this, _| this.touched = Some(Instant::now()))
                            .ok();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }

    fn press(&mut self, down: bool, cx: &mut Context<Self>) {
        if down || self.is_pressed {
            self.touched = Some(Instant::now());
        }
        if self.is_pressed != down {
            self.is_pressed = down;
            self.redraw(cx);
        }
    }

    fn pointers(&mut self, lay: &Lay, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let state = self.models.talk.read(cx).state().clone();
        let now = Instant::now();
        let mut all = Vec::new();
        for (place, agent) in state.agents.iter().enumerate() {
            let Some(pointer) = self.pointers.get_mut(&agent.id) else {
                continue;
            };
            let Some(leg) = &pointer.glide.leg else {
                continue;
            };
            let Some(at) = pointer.place.as_ref() else {
                continue;
            };
            let Some(goal) = lay.spot(at) else {
                pointer.shown = None;
                continue;
            };
            let from = pointer.from.unwrap_or(goal);
            let part = leg.progress(now);
            let between = |from: f32, to: f32| from + (to - from) * part;
            let spot = (between(from.0, goal.0), between(from.1, goal.1));
            pointer.shown = Some(spot);
            let ink = theme::agent(place);
            if let Whereabouts::Time(from, Some(until)) = at {
                all.push(lay.band(*from, *until, ink));
            }
            all.push(self.mark(&agent.id, &agent.name, spot, lay, ink, cx));
        }
        all
    }

    fn mark(
        &self,
        id: &str,
        name: &str,
        (x, y): Spot,
        lay: &Lay,
        ink: Rgba,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (width, height) = lay.room;
        let beyond = match () {
            () if x < 0.0 => Some(Icon::ChevronLeft),
            () if x > width => Some(Icon::ChevronRight),
            () if y < 0.0 => Some(Icon::Send),
            () if y > height => Some(Icon::ArrowDown),
            () => None,
        };
        let x = x.clamp(INSIDE.min(width), (width - INSIDE).max(0.0));
        let y = y.clamp(INSIDE.min(height), (height - INSIDE).max(0.0));
        let agent = id.to_string();
        let pill = div()
            .id(gpui::SharedString::from(format!("pointer-{id}")))
            .role(Role::Button)
            .aria_label(format!("{name} works here"))
            .absolute()
            .top(px((y + 12.0).min((height - 22.0).max(0.0))))
            .h(px(20.0))
            .px(px(7.0))
            .flex()
            .items_center()
            .gap(px(3.0))
            .rounded_full()
            .bg(ink)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| this.show_agent(&agent, cx)))
            .children(beyond.map(|face| icon(face, 11.0, theme::ON_PRIMARY)))
            .child(
                div()
                    .type_size(theme::SMALL)
                    .font_weight(theme::MEDIUM)
                    .text_color(theme::ON_PRIMARY)
                    .child(name.to_string()),
            );
        let pill = match x > width - NAME_ROOM {
            true => pill.right(px(width - x + 2.0)),
            false => pill.left(px(x + 10.0)),
        };
        let tip = beyond.is_none().then(|| arrow((x, y), ink));
        div()
            .absolute()
            .inset_0()
            .children(tip)
            .child(pill)
            .into_any_element()
    }
}

/// Items that are new, or have other settings than before.
fn changed(before: &Board, now: &Board) -> Vec<Id> {
    let is_other = |id: &str| {
        let pair = before.clip(id).zip(now.clip(id));
        pair.is_none_or(|(old, new)| !Arc::ptr_eq(&old.item, &new.item) && old.item != new.item)
    };
    let all = now.clips().map(|(_, clip)| clip.id());
    all.filter(|id| is_other(id)).map(str::to_string).collect()
}

fn arrow((x, y): Spot, ink: Rgba) -> impl IntoElement {
    const SHAPE: [(f32, f32); 7] = [
        (0.0, 0.0),
        (0.0, 15.0),
        (3.9, 11.4),
        (6.5, 17.2),
        (9.0, 16.1),
        (6.5, 10.5),
        (11.6, 10.3),
    ];
    let paint = move |area: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let at = |(x, y): (f32, f32)| area.origin + point(px(x + 1.0), px(y + 1.0));
        let border = theme::faded(0x000000, 0.7);
        for (path, colour) in [
            (PathBuilder::stroke(px(2.0)), border),
            (PathBuilder::fill(), ink),
        ] {
            paint_shape(path, SHAPE.map(at), colour, window);
        }
    };
    canvas(|_, _, _| (), paint)
        .absolute()
        .left(px(x - 1.0))
        .top(px(y - 1.0))
        .size(px(20.0))
}

fn paint_shape(
    mut path: PathBuilder,
    corners: [Point<Pixels>; 7],
    colour: Rgba,
    window: &mut Window,
) {
    path.move_to(corners[0]);
    for corner in &corners[1..] {
        path.line_to(*corner);
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

impl Lay {
    fn middle(&self, lane: usize) -> f32 {
        let (top, height) = self.rows.get(lane);
        top + height / 2.0 - self.down
    }

    fn middle_of(&self, track: &str) -> Option<f32> {
        let lane = self.board.lanes.iter().position(|it| it.id() == track)?;
        Some(self.middle(lane))
    }

    fn of_item(&self, id: &str, part: Part) -> Option<Spot> {
        let at = self.board.find(id)?;
        let clip = self.board.at(at);
        let into = match part {
            Part::Start => 0.0,
            Part::Middle => clip.duration / 2.0,
            Part::End => clip.duration,
            Part::At(frames) => frames.clamp(0.0, clip.duration),
        };
        Some((self.scale.x(clip.start + into), self.middle(at.lane)))
    }

    /// None where nothing on the timeline is meant.
    fn spot(&self, place: &Whereabouts) -> Option<Spot> {
        match place {
            Whereabouts::Item {
                id,
                part,
                until_then,
            } => self.of_item(id, *part).or_else(|| {
                let (track, frame) = until_then.as_ref()?;
                let lane = track.as_ref().and_then(|track| self.middle_of(track));
                Some((self.scale.x(*frame), lane.unwrap_or(TOP)))
            }),
            Whereabouts::Time(from, _) => Some((self.scale.x(*from), TOP)),
            Whereabouts::Track(track) => Some((24.0, self.middle_of(track)?)),
            Whereabouts::Media(media) => {
                let clip = self.board.clips_with(media).next()?;
                self.of_item(clip.id(), Part::Middle)
            }
            Whereabouts::Same | Whereabouts::Away => None,
        }
    }

    fn bounds_of(&self, id: &str) -> Option<Bounds<Pixels>> {
        let at = self.board.find(id)?;
        let clip = self.board.at(at);
        let row = self.rows.get(at.lane);
        let place = clip_box(row, &self.scale, clip.start, clip.duration);
        Some(Bounds::new(
            point(px(place.x), px(place.y - self.down)),
            size(px(place.w), px(place.h)),
        ))
    }

    /// The stretch an agent looks at, along the upper edge.
    fn band(&self, from: f64, until: f64, ink: Rgba) -> AnyElement {
        let (left, right) = (self.scale.x(from).max(0.0), self.scale.x(until));
        let width = (right.min(self.room.0) - left).max(0.0);
        let paint = move |area: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            window.paint_quad(fill(area, ink));
        };
        canvas(|_, _, _| (), paint)
            .absolute()
            .left(px(left))
            .top_0()
            .w(px(width))
            .h(px(2.0))
            .into_any_element()
    }
}

impl Render for Pointers {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        if self.pointers.values().any(|it| it.glide.is_gliding(now)) {
            window.request_animation_frame();
        }
        let ground = div().relative().size_full().overflow_hidden();
        let Some(lay) = self.lay(cx) else {
            return ground;
        };
        let marks = match self.is_pressed {
            true => Vec::new(),
            false => self.pointers(&lay, cx),
        };
        ground.child(self.ground(&lay, cx)).children(marks)
    }
}

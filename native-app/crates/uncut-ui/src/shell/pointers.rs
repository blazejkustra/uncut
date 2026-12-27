//! The agents at work: a pointer for each one at what it touches, on the lanes, over the picture or
//! at a word of the transcript. With no such place its name waits beside the chat.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, DispatchPhase, Entity, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, PathBuilder, Pixels, Point,
    Render, Rgba, Role, ScrollEvent, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    div, fill, point, px, size,
};

use super::library::Library;
use super::viewer::Viewer;
use crate::agent::{Glide, Status, Whereabouts};
use crate::assets::Icon;
use crate::desk::{Models, Section};
use crate::layout::TITLE_BAR;
use crate::menus::Ask;
use crate::parts::{Look as _, icon};
use crate::theme;
use crate::timeline::lay::Lay;

/// Following waits this long after the user touched the timeline.
const RESTS_AFTER_TOUCH: Duration = Duration::from_secs(3);
/// How far from an edge a pointer stays that points out of view.
const INSIDE: f32 = 10.0;
/// Nearer to the right edge the name goes to the pointer's left.
const NAME_ROOM: f32 = 130.0;
/// The first name beside the chat, the way down to the next one, and the space to the chat.
const WAITS_AT: f32 = TITLE_BAR + 84.0;
const WAITS_EVERY: f32 = 34.0;
const BESIDE_CHAT: f32 = 8.0;

type Spot = (f32, f32);

#[derive(Default)]
struct Pointer {
    glide: Glide,
    place: Option<Whereabouts>,
    from: Option<Spot>,
    shown: Option<Spot>,
}

#[derive(Clone, Copy, PartialEq)]
enum Site {
    Lanes,
    Picture,
    Transcript,
    Chat,
}

/// Where the panels are that pointers go to, in the window.
#[derive(Clone, Copy, Default, PartialEq)]
struct Sites {
    lanes: Option<Bounds<Pixels>>,
    picture: Option<Bounds<Pixels>>,
    transcript: Option<Bounds<Pixels>>,
    chat: Option<f32>,
    width: f32,
}

struct Goal {
    site: Site,
    at: Spot,
    /// Which way what it points at lies out of view.
    beyond: Option<Icon>,
}

pub struct Pointers {
    models: Models,
    viewer: Entity<Viewer>,
    library: Entity<Library>,
    pointers: HashMap<String, Pointer>,
    touched: Option<Instant>,
    pressed: Option<Site>,
}

fn within(site: Site, (x, y): Spot, area: Bounds<Pixels>) -> Goal {
    let (left, right) = (f32::from(area.left()), f32::from(area.right()));
    let (top, bottom) = (f32::from(area.top()), f32::from(area.bottom()));
    let beyond = match () {
        () if x < left => Some(Icon::ChevronLeft),
        () if x > right => Some(Icon::ChevronRight),
        () if y < top => Some(Icon::Send),
        () if y > bottom => Some(Icon::ArrowDown),
        () => None,
    };
    let inside = |at: f32, from: f32, to: f32| at.min(to - INSIDE).max(from + INSIDE);
    let at = match beyond {
        Some(_) => (inside(x, left, right), inside(y, top, bottom)),
        None => (x, y),
    };
    Goal { site, at, beyond }
}

impl Sites {
    fn beside_chat(&self, row: usize) -> Goal {
        let right = self
            .chat
            .map_or(self.width - 2.0 * BESIDE_CHAT, |left| left - BESIDE_CHAT);
        Goal {
            site: Site::Chat,
            at: (right, WAITS_AT + row as f32 * WAITS_EVERY),
            beyond: None,
        }
    }

    fn under(&self, at: Point<Pixels>) -> Option<Site> {
        let is_in = |area: Option<Bounds<Pixels>>| area.is_some_and(|area| area.contains(&at));
        match () {
            () if is_in(self.lanes) => Some(Site::Lanes),
            () if is_in(self.transcript) => Some(Site::Transcript),
            () if is_in(self.picture) => Some(Site::Picture),
            () if self.chat.is_some_and(|left| f32::from(at.x) >= left) => Some(Site::Chat),
            () => None,
        }
    }
}

impl Pointers {
    pub fn new(
        models: Models,
        viewer: Entity<Viewer>,
        library: Entity<Library>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&models.talk, |this, _, cx| this.take_stops(cx))
            .detach();
        cx.observe(&models.session, |this, _, cx| this.redraw(cx))
            .detach();
        cx.observe(&models.stage, |this, _, cx| this.redraw(cx))
            .detach();
        cx.observe(&models.desk, |this, _, cx| this.redraw(cx))
            .detach();
        cx.observe(&viewer, |this, _, cx| this.redraw(cx)).detach();
        let transcript = library.read(cx).transcript().clone();
        cx.observe(&transcript, |this, _, cx| this.redraw(cx))
            .detach();
        Self {
            models,
            viewer,
            library,
            pointers: HashMap::new(),
            touched: None,
            pressed: None,
        }
    }

    fn redraw(&self, cx: &mut Context<Self>) {
        if !self.pointers.is_empty() {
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
        let is_read = matches!(place, Whereabouts::Words { .. });
        if rests || is_read || !self.models.talk.read(cx).follows {
            return;
        }
        let Some(lay) = Lay::now(&self.models, cx) else {
            return;
        };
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

    fn sites_now(&self, window: &Window, cx: &App) -> Sites {
        let desk = self.models.desk.read(cx);
        let size_of_panels = desk.goal(window);
        let stage = self.models.stage.read(cx);
        let has_lanes =
            size_of_panels.timeline > 0.0 && !size_of_panels.is_chat && !stage.shows_mixer;
        let is_read = size_of_panels.library > 0.0 && desk.section == Section::Transcript;
        let width = f32::from(window.viewport_size().width);
        let picture = self.viewer.read(cx).picture_place();
        Sites {
            lanes: has_lanes.then(|| {
                let corner = point(px(stage.corner.0), px(stage.corner.1));
                Bounds::new(corner, size(px(stage.width), px(stage.height)))
            }),
            picture: picture.filter(|_| !desk.shows_plan),
            transcript: is_read.then(|| self.library.read(cx).transcript().read(cx).in_sight()),
            chat: (size_of_panels.chat > 0.0).then_some(width - size_of_panels.chat),
            width,
        }
    }

    fn goal(
        &self,
        place: &Whereabouts,
        sites: &Sites,
        lay: Option<&Lay>,
        cx: &App,
    ) -> Option<Goal> {
        if let (Whereabouts::Picture(..), Some(picture)) = (place, sites.picture) {
            let middle = picture.center();
            return Some(within(
                Site::Picture,
                (middle.x.into(), middle.y.into()),
                picture,
            ));
        }
        if let (Whereabouts::Words { item, media, first }, Some(area)) = (place, sites.transcript) {
            let transcript = self.library.read(cx).transcript().read(cx);
            let (item, media) = (item.as_deref(), media.as_deref());
            if let Some(word) = transcript.word_of(item, media, *first, cx) {
                return Some(within(Site::Transcript, word, area));
            }
        }
        let (lanes, lay) = sites.lanes.zip(lay)?;
        let (x, y) = lay.spot(place)?;
        let (left, top) = lay.corner;
        Some(within(Site::Lanes, (left + x, top + y), lanes))
    }

    fn show_agent(&self, id: &str, cx: &mut Context<Self>) {
        self.models.talk.update(cx, |talk, cx| talk.show(id, cx));
        self.models
            .desk
            .update(cx, |_, cx| cx.emit(Ask::WriteMessage));
    }

    /// Hears presses, and sees when the panels were drawn elsewhere than the pointers thought.
    fn ground(&self, used: Sites, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (this, heard) = (cx.weak_entity(), cx.weak_entity());
        canvas(
            move |_, window, cx| {
                let now = this.upgrade().map(|it| it.read(cx).sites_now(window, cx));
                if now.is_some_and(|now| now != used) {
                    cx.defer(move |cx| {
                        this.update(cx, |_, cx| cx.notify()).ok();
                    });
                }
            },
            move |_, (), window, _| {
                let (pressed, let_go, scrolled) = (heard.clone(), heard.clone(), heard);
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        let site = used.under(event.position);
                        pressed.update(cx, |this, cx| this.press(site, cx)).ok();
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let_go.update(cx, |this, cx| this.press(None, cx)).ok();
                    }
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    let is_there = used.under(event.position) == Some(Site::Lanes);
                    if phase == DispatchPhase::Capture && is_there {
                        let now = Instant::now();
                        scrolled.update(cx, |this, _| this.touched = Some(now)).ok();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }

    /// The pointers of a panel make room while the mouse is held in it.
    fn press(&mut self, site: Option<Site>, cx: &mut Context<Self>) {
        if [site, self.pressed].contains(&Some(Site::Lanes)) {
            self.touched = Some(Instant::now());
        }
        if self.pressed != site {
            self.pressed = site;
            self.redraw(cx);
        }
    }

    fn pointers(&mut self, sites: &Sites, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let state = self.models.talk.read(cx).state().clone();
        let lay = Lay::now(&self.models, cx);
        let now = Instant::now();
        let mut all = Vec::new();
        for (row, agent) in state.agents.iter().enumerate() {
            let pointer = self.pointers.get(&agent.id);
            let Some((place, leg)) =
                pointer.and_then(|it| it.place.as_ref().zip(it.glide.leg.as_ref()))
            else {
                continue;
            };
            let waits = sites.beside_chat(row);
            let from = pointer.and_then(|it| it.from).unwrap_or(waits.at);
            let goal = self.goal(place, sites, lay.as_ref(), cx);
            let goal = goal.unwrap_or(waits);
            let part = leg.progress(now);
            let between = |from: f32, to: f32| from + (to - from) * part;
            let spot = (between(from.0, goal.at.0), between(from.1, goal.at.1));
            let stretch = match place {
                Whereabouts::Time(from, Some(until)) | Whereabouts::Picture(from, until) => {
                    Some((*from, *until))
                }
                _ => None,
            };
            if let Some(pointer) = self.pointers.get_mut(&agent.id) {
                pointer.shown = Some(spot);
            }
            let ink = theme::agent(row);
            let has_room = |site| self.pressed != Some(site);
            if let Some(((from, until), lay)) = stretch.zip(lay.as_ref())
                && sites.lanes.is_some()
                && has_room(Site::Lanes)
            {
                all.push(band(lay, lay.stretch(from, until), ink));
            }
            if has_room(goal.site) {
                all.push(self.mark(&agent.id, &agent.name, spot, &goal, sites.width, ink, cx));
            }
        }
        all
    }

    #[expect(clippy::too_many_arguments)]
    fn mark(
        &self,
        id: &str,
        name: &str,
        (x, y): Spot,
        goal: &Goal,
        width: f32,
        ink: Rgba,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let agent = id.to_string();
        let waits = goal.site == Site::Chat;
        let pill = div()
            .id(gpui::SharedString::from(format!("pointer-{id}")))
            .role(Role::Button)
            .aria_label(format!("{name} works here"))
            .absolute()
            .top(px(if waits { y } else { y + 12.0 }))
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
            .children(goal.beyond.map(|face| icon(face, 11.0, theme::ON_PRIMARY)))
            .child(
                div()
                    .type_size(theme::SMALL)
                    .font_weight(theme::MEDIUM)
                    .text_color(theme::ON_PRIMARY)
                    .child(name.to_string()),
            );
        let pill = match waits || x > width - NAME_ROOM {
            true => pill.right(px(width - x)),
            false => pill.left(px(x + 10.0)),
        };
        let has_tip = goal.beyond.is_none() && !waits;
        div()
            .absolute()
            .inset_0()
            .children(has_tip.then(|| arrow((x, y), ink)))
            .child(pill)
            .into_any_element()
    }
}

/// The stretch an agent looks at, along the upper edge of the lanes.
fn band(lay: &Lay, (left, right): (f32, f32), ink: Rgba) -> AnyElement {
    let paint = move |area: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        window.paint_quad(fill(area, ink));
    };
    canvas(|_, _, _| (), paint)
        .absolute()
        .left(px(lay.corner.0 + left))
        .top(px(lay.corner.1))
        .w(px(right - left))
        .h(px(2.0))
        .into_any_element()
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

impl Render for Pointers {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ground = div().relative().size_full().overflow_hidden();
        if self.pointers.is_empty() {
            return ground;
        }
        let now = Instant::now();
        let is_gliding = self.pointers.values().any(|it| it.glide.is_gliding(now));
        if is_gliding || self.models.desk.read(cx).is_moving() {
            window.request_animation_frame();
        }
        let sites = self.sites_now(window, cx);
        let marks = self.pointers(&sites, cx);
        ground.child(self.ground(sites, cx)).children(marks)
    }
}

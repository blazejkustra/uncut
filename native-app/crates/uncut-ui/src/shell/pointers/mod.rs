//! The agents at work: a pointer for each one at what it touches, on the lanes, over the picture or
//! at a word of the transcript. With no such place its name waits beside the chat.

mod marks;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, DispatchPhase, Entity, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render, Rgba,
    ScrollEvent, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, point, px,
    size,
};

use self::marks::{NAME_HIGH, Name, Seat, arrow, band};
use super::library::Library;
use super::viewer::Viewer;
use crate::agent::{Agent, Glide, Status, Whereabouts, helper_progress};
use crate::assets::Icon;
use crate::desk::{Models, Section};
use crate::layout::TITLE_BAR;
use crate::menus::{Ask, ask_panel};
use crate::theme;
use crate::timeline::lay::Lay;

/// Following waits this long after the user touched the timeline.
const RESTS_AFTER_TOUCH: Duration = Duration::from_secs(3);
/// How far from an edge a pointer stays that points out of view.
const INSIDE: f32 = 10.0;
/// The first name beside the chat, the way down to the next one, and the space to the chat.
const WAITS_AT: f32 = TITLE_BAR + 84.0;
/// Beside the tabs of the Inspector, over none of its fields.
const WAITS_AT_INSPECTOR: f32 = TITLE_BAR + (theme::HEAD - NAME_HIGH) / 2.0;
const WAITS_EVERY: f32 = 34.0;
const BESIDE_CHAT: f32 = 8.0;
const MOST_HELPERS: usize = 4;
/// From one name of a helper to the next.
const STACKED_EVERY: f32 = 20.0;

type Spot = (f32, f32);

#[derive(Default)]
struct Pointer {
    glide: Glide,
    place: Option<Whereabouts>,
    from: Option<Spot>,
    shown: Option<Spot>,
    helpers: HashMap<String, Small>,
}

/// The pointer of a helper: the corner of its name.
struct Small {
    place: Option<Whereabouts>,
    from: Spot,
    since: Instant,
    shown: Spot,
}

/// An agent's own pointer as it is drawn, for what stacks at its name.
struct Shown {
    site: Site,
    seat: Seat,
    corner: Spot,
    width: f32,
    drawn: Vec<AnyElement>,
}

impl Shown {
    fn stacked(&self, index: usize, width: f32, goes_up: bool) -> Spot {
        let (left, top) = self.corner;
        let further = STACKED_EVERY * index as f32;
        let left = match self.seat.is_left {
            true => left + self.width - width,
            false => left,
        };
        match goes_up {
            true => (left, top - STACKED_EVERY - further),
            false => (left, top + NAME_HIGH + 4.0 + further),
        }
    }
}

fn between(from: Spot, to: Spot, part: f32) -> Spot {
    let at = |from: f32, to: f32| from + (to - from) * part;
    (at(from.0, to.0), at(from.1, to.1))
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
    names_wait_at: f32,
    width: f32,
    height: f32,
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
    /// A helper's pointer is on its way.
    is_gliding: bool,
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
    fn beside_chat(&self, y: f32) -> Goal {
        let right = self
            .chat
            .map_or(self.width - 2.0 * BESIDE_CHAT, |left| left - BESIDE_CHAT);
        Goal {
            site: Site::Chat,
            at: (right, y),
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
            is_gliding: false,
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
        let mut has_helpers = false;
        for agent in working {
            let pointer = self.pointers.entry(agent.id.clone()).or_default();
            pointer.glide.take(&agent.hand.stops, now);
            let shown = pointer.helpers.len();
            has_helpers |= shown > 0 || !agent.hand.helpers.is_empty();
        }
        if has_helpers {
            cx.notify();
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
        let room = window.viewport_size();
        let width = f32::from(room.width);
        let picture = self.viewer.read(cx).picture_place();
        Sites {
            lanes: has_lanes.then(|| {
                let corner = point(px(stage.corner.0), px(stage.corner.1));
                Bounds::new(corner, size(px(stage.width), px(stage.height)))
            }),
            picture: picture.filter(|_| !desk.shows_plan),
            transcript: is_read.then(|| self.library.read(cx).transcript().read(cx).in_sight()),
            chat: (size_of_panels.chat > 0.0).then_some(width - size_of_panels.chat),
            names_wait_at: match size_of_panels.inspector > 0.0 {
                true => WAITS_AT_INSPECTOR,
                false => WAITS_AT,
            },
            width,
            height: room.height.into(),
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

    fn pointers(
        &mut self,
        sites: &Sites,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let state = self.models.talk.read(cx).state().clone();
        let lay = Lay::now(&self.models, cx);
        let mut waits_at = sites.names_wait_at;
        let mut all = Vec::new();
        for (row, agent) in state.agents.iter().enumerate() {
            let waits = sites.beside_chat(waits_at);
            waits_at += WAITS_EVERY;
            let ink = theme::agent(row);
            let Some(shown) = self.main(agent, waits, ink, sites, lay.as_ref(), window, cx) else {
                continue;
            };
            if shown.site == Site::Chat {
                waits_at += STACKED_EVERY * agent.hand.helpers.len().min(MOST_HELPERS) as f32;
            }
            all.extend(self.helpers(agent, &shown, ink, sites, lay.as_ref(), window, cx));
            all.extend(shown.drawn);
        }
        all
    }

    #[expect(clippy::too_many_arguments)]
    fn main(
        &mut self,
        agent: &Agent,
        waits: Goal,
        ink: Rgba,
        sites: &Sites,
        lay: Option<&Lay>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Shown> {
        let pointer = self.pointers.get(&agent.id)?;
        let part = pointer.glide.leg.as_ref()?.progress(Instant::now());
        let place = pointer.place.as_ref();
        let from = pointer.from.unwrap_or(waits.at);
        let goal = place.and_then(|place| self.goal(place, sites, lay, cx));
        let goal = goal.unwrap_or(waits);
        let spot = between(from, goal.at, part);
        let stretch = match place {
            Some(Whereabouts::Time(from, Some(until)) | Whereabouts::Picture(from, until)) => {
                Some((*from, *until))
            }
            _ => None,
        };
        let mut drawn = Vec::new();
        if let Some(((from, until), lay)) = stretch.zip(lay)
            && sites.lanes.is_some()
            && self.pressed != Some(Site::Lanes)
        {
            drawn.push(band(lay, lay.stretch(from, until), ink));
        }
        let others = agent.hand.helpers.len().saturating_sub(MOST_HELPERS);
        let name = Name::new(&agent.name, others, goal.beyond, window);
        let width = name.width;
        let seat = Seat::find(&goal, width, sites, lay);
        if let Some(pointer) = self.pointers.get_mut(&agent.id) {
            pointer.shown = Some(spot);
        }
        let corner = seat.corner(spot, width);
        if self.pressed != Some(goal.site) {
            let takes_clicks = seat.is_free && part >= 1.0;
            let has_tip = goal.beyond.is_none() && goal.site != Site::Chat;
            drawn.extend(has_tip.then(|| arrow(spot, 1.0, ink).into_any_element()));
            let pill = name.pill(&agent.id, corner, ink);
            drawn.push(match takes_clicks {
                true => {
                    let id = agent.id.clone();
                    pill.cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            ask_panel(Ask::ShowWork(id.clone()), &this.models, cx);
                        }))
                        .into_any_element()
                }
                false => pill.into_any_element(),
            });
        }
        Some(Shown {
            site: goal.site,
            seat,
            corner,
            width,
            drawn,
        })
    }

    /// Smaller ones for those that work for the agent: where they work, else in a stack at its name.
    #[expect(clippy::too_many_arguments)]
    fn helpers(
        &mut self,
        agent: &Agent,
        main: &Shown,
        ink: Rgba,
        sites: &Sites,
        lay: Option<&Lay>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (now, jumps) = (Instant::now(), cx.reduce_motion());
        let helpers = agent.hand.helpers.iter().take(MOST_HELPERS);
        let mut all = Vec::new();
        let mut kept = HashMap::new();
        let count = agent.hand.helpers.len().min(MOST_HELPERS);
        let goes_up = main.seat.is_above
            || main.corner.1 + NAME_HIGH + STACKED_EVERY * count as f32 > sites.height;
        let mut stacked = 0;
        for helper in helpers {
            let name = Name::small(&helper.name, window);
            let place = helper.at.as_ref();
            let own = place.and_then(|place| self.goal(place, sites, lay, cx));
            let corner = match &own {
                Some(goal) => (goal.at.0 + 7.0, goal.at.1 + 9.0),
                None => {
                    stacked += 1;
                    main.stacked(stacked - 1, name.width, goes_up)
                }
            };
            let before = self.pointers.get(&agent.id);
            let before = before.and_then(|it| it.helpers.get(&helper.id));
            let set_out = match before {
                Some(before) if before.place == helper.at => (before.from, before.since),
                Some(before) => (before.shown, now),
                None => (main.corner, now),
            };
            let part = helper_progress(set_out.1, now, jumps);
            let shown = between(set_out.0, corner, part);
            kept.insert(
                helper.id.clone(),
                Small {
                    place: helper.at.clone(),
                    from: set_out.0,
                    since: set_out.1,
                    shown,
                },
            );
            self.is_gliding |= part < 1.0;
            let site = own.as_ref().map_or(main.site, |goal| goal.site);
            if self.pressed == Some(site) {
                continue;
            }
            let has_tip = own.is_some_and(|goal| goal.beyond.is_none());
            let tip = (shown.0 - 7.0, shown.1 - 9.0);
            all.extend(has_tip.then(|| arrow(tip, 0.7, ink).into_any_element()));
            all.push(name.pill(&helper.id, shown, ink).into_any_element());
        }
        if let Some(pointer) = self.pointers.get_mut(&agent.id) {
            pointer.helpers = kept;
        }
        all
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
        let sites = self.sites_now(window, cx);
        self.is_gliding = is_gliding;
        let marks = self.pointers(&sites, window, cx);
        if self.is_gliding || self.models.desk.read(cx).is_moving() {
            window.request_animation_frame();
        }
        ground.child(self.ground(sites, cx)).children(marks)
    }
}

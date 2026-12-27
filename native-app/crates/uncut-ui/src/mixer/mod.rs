//! The Mixer, in the place of the lanes: a strip for each track that sounds, and the master.

pub mod ducking;
mod gauge;
mod graph;
mod master;
mod panel;
mod response;
mod strip;
mod waits;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, Role, ScrollHandle, StatefulInteractiveElement as _,
    Styled as _, Window, canvas, div, px,
};
use uncut_model::{Id, Item, MediaKind};

use self::gauge::{Gauge, Meters};
use crate::desk::Models;
use crate::parts::{filling, kept, nothing};
use crate::preferences::on_preferences;
use crate::theme;
use crate::timeline::board::{Board, Clip, Lane, LaneKind};
use crate::timeline::plan::Switch;

/// Whose level a meter shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Master,
    Track(Id),
}

/// Where the strips left room for their meters, and the area they are seen in.
#[derive(Default)]
struct Places {
    meters: HashMap<Source, (Bounds<Pixels>, Bounds<Pixels>)>,
}

type Placed = Rc<RefCell<Places>>;

pub struct Mixer {
    strips: Entity<Strips>,
    meters: Entity<Meters>,
    pub gauge: Entity<Gauge>,
}

impl Mixer {
    pub fn new(models: &Models, cx: &mut Context<Self>) -> Self {
        let places = Placed::default();
        let gauge = cx.new(|cx| Gauge::new(models.clone(), cx));
        Self {
            strips: cx.new(|cx| Strips::new(models.clone(), places.clone(), cx)),
            meters: cx.new(|cx| Meters::new(gauge.clone(), places, cx)),
            gauge,
        }
    }
}

impl Render for Mixer {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .bg(theme::PANEL)
            .child(kept(&self.strips, filling(), window))
            .child(div().absolute().inset_0().child(self.meters.clone()))
    }
}

struct Strips {
    models: Models,
    places: Placed,
    scroll: ScrollHandle,
}

impl Strips {
    fn new(models: Models, places: Placed, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.loudness, |_, _, cx| cx.notify())
            .detach();
        on_preferences(cx, |_, cx| cx.notify());
        Self {
            models,
            places,
            scroll: ScrollHandle::new(),
        }
    }

    /// Leaves room for a meter, and says where it is.
    fn meter(&self, source: Source, width: f32) -> impl IntoElement + use<> {
        let places = self.places.clone();
        let scroll = (source != Source::Master).then(|| self.scroll.clone());
        let place = canvas(
            |_, _, _| (),
            move |bounds, (), _, _| {
                let seen_in = scroll.map_or(bounds, |it| it.bounds());
                places.borrow_mut().meters.insert(source, (bounds, seen_in));
            },
        );
        div()
            .flex_none()
            .w(px(width))
            .h_full()
            .child(place.size_full())
    }
}

/// A clip whose sound its own track plays: linked sounds and ramps leave a picture silent.
fn has_sound(clip: &Clip) -> bool {
    let item: &Item = &clip.item;
    let is_silent = item.mute == Some(true) || item.speed_keys.is_some();
    let Some(media) = clip.media.as_ref().filter(|_| !is_silent) else {
        return false;
    };
    let probe = media.probe.as_ref();
    match media.kind {
        MediaKind::Audio => true,
        MediaKind::Video => probe.is_some_and(|probe| probe.has_audio == Some(true)),
        MediaKind::Image => false,
    }
}

/// A solo stays in reach also when its track has nothing to play.
pub fn sounds(lane: &Lane) -> bool {
    lane.kind == LaneKind::Sound
        || lane.clips.iter().any(has_sound)
        || Switch::Solo.is_on(&lane.track)
}

impl Render for Strips {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.places.borrow_mut().meters.clear();
        let board = self.models.session.read(cx).board();
        let Some(board) = board else {
            return div().into_any_element();
        };
        let board: &Board = &board;
        let strips: Vec<AnyElement> = board
            .lanes
            .iter()
            .filter(|lane| sounds(lane))
            .map(|lane| self.strip(board, lane).into_any_element())
            .collect();
        let strips = match strips.is_empty() {
            true => nothing(
                "Nothing makes sound yet",
                "Add a clip with sound or music, and its track shows up here.",
            )
            .into_any_element(),
            false => div()
                .id("strips")
                .role(Role::Group)
                .aria_label("Tracks")
                .size_full()
                .overflow_x_scroll()
                .track_scroll(&self.scroll)
                .flex()
                .children(strips)
                .into_any_element(),
        };
        div()
            .id("mixer")
            .role(Role::Group)
            .aria_label("Mixer")
            .size_full()
            .flex()
            .child(div().flex_1().min_w_0().h_full().child(strips))
            .child(self.master(board, cx))
            .into_any_element()
    }
}

//! What changes on screen, and which of it a sound lands on.

use uncut_compat::number::round;
use uncut_model::{Frame, Item, ItemType, Track};

use super::names::SfxKind;
use super::parts::Effect;
use crate::context::Context;
use crate::text::label;

const BEFORE_SECONDS: f64 = 0.1;
const AFTER_SECONDS: f64 = 0.2;
const RISER_LEAD_SECONDS: f64 = 0.4;

pub(crate) struct VisualEvent {
    pub frame: Frame,
    /// Its words in messages.
    pub what: String,
    /// A text that comes, lands or goes. Nobody clicks there.
    pub is_text: bool,
    /// For what moves inside itself, where the app can't see when: how long it may.
    pub until: Option<Frame>,
}

/// By frame.
pub(crate) struct Events {
    list: Vec<VisualEvent>,
    longest: Frame,
}

impl Events {
    pub fn new(context: &Context) -> Self {
        let mut list = Vec::new();
        for (track, item, start) in context.shown_items() {
            if item.item_type != ItemType::Captions {
                add_events(context, track, item, start, &mut list);
            }
        }
        list.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        let lengths = list.iter().map(|event| event.length());
        let longest = lengths.fold(0.0, f64::max);
        Self { list, longest }
    }

    /// What an effect lands on: a whoosh over its first second, a riser with its end, the others
    /// with their start.
    pub fn hit_by(&self, effect: &Effect, fps: f64) -> Vec<&VisualEvent> {
        let before = round(BEFORE_SECONDS * fps);
        let after = f64::max(2.0, round(AFTER_SECONDS * fps));
        let (start, length) = (effect.start, effect.item.duration);
        let end = start + length;
        let (from, to) = match effect.sound.name.kind {
            SfxKind::Whoosh => (start - before, start + length.min(fps)),
            SfxKind::Riser => (end - round(RISER_LEAD_SECONDS * fps), end + after),
            _ => (start - before, start + after),
        };
        self.within(from, to).collect()
    }

    fn within(&self, from: Frame, to: Frame) -> impl Iterator<Item = &VisualEvent> {
        let first = self.first_at(from - self.longest);
        let events = self.list[first..].iter();
        let events = events.take_while(move |event| event.frame <= to);
        events.filter(move |event| event.until.unwrap_or(event.frame) >= from)
    }

    /// The first of the nearest to a frame.
    pub fn nearest(&self, frame: Frame) -> Option<&VisualEvent> {
        let next = self.first_at(frame);
        let later = self.list.get(next);
        let earlier = next.checked_sub(1).map(|last| self.list[last].frame);
        let Some(earlier) = earlier else {
            return later;
        };
        if later.is_some_and(|later| later.frame - frame < frame - earlier) {
            return later;
        }
        self.list.get(self.first_at(earlier))
    }

    fn first_at(&self, frame: Frame) -> usize {
        self.list.partition_point(|event| event.frame < frame)
    }

    /// How often something new comes on screen in a stretch.
    pub fn cuts_in(&self, start: Frame, end: Frame) -> usize {
        let within = &self.list[self.first_at(start)..self.first_at(end)];
        let cuts = within.iter().filter(|event| {
            let is_old = event.what.ends_with("leaving") || event.what.ends_with("landing");
            !is_old && event.until.is_none()
        });
        cuts.count()
    }
}

impl VisualEvent {
    fn length(&self) -> Frame {
        self.until.map_or(0.0, |until| until - self.frame)
    }
}

fn add_events(
    context: &Context,
    track: &Track,
    item: &Item,
    start: Frame,
    list: &mut Vec<VisualEvent>,
) {
    let is_text = item.item_type == ItemType::Text;
    let name = if is_text {
        format!("\"{}\"", label(item.text.as_deref()))
    } else {
        item.name.clone().unwrap_or_else(|| item.id.clone())
    };
    let mut add = |frame: Frame, what: String, is_text: bool, until: Option<Frame>| {
        list.push(VisualEvent {
            frame,
            what,
            is_text,
            until,
        });
    };
    if start > 0.0 {
        let what = if track.is_main() {
            format!("the cut to {name}")
        } else {
            format!("{name} appearing")
        };
        add(start, what, is_text, None);
    }
    let moves_itself = match item.item_type {
        ItemType::Graphic => Some(item.duration),
        ItemType::Component => Some(item.duration.min(context.fps)),
        _ => None,
    };
    if let Some(length) = moves_itself {
        let until = Some(start + length);
        add(start, format!("{name}'s own animation"), false, until);
    }
    let move_in = item.animation.as_ref().and_then(|moves| moves.get("in"));
    if let Some(move_in) = move_in.filter(|move_in| move_in.duration != 0.0) {
        add(
            start + move_in.duration,
            format!("{name} landing"),
            is_text,
            None,
        );
    }
    for key in item.keys.iter().flatten().filter(|key| key.frame > 0.0) {
        let what = format!("{name}'s move at its key");
        add(start + key.frame, what, false, None);
    }
    let end = start + item.duration;
    if end < context.end && !track.is_main() {
        add(end, format!("{name} leaving"), is_text, None);
    }
}

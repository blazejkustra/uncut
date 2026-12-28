//! Shots with a zoom on a part of the picture. The zoom keeps its part, and the rest of the shot is
//! framed for whoever is in it.

use uncut_model::{Canvas, Frame, Item, Keyframe, Media};

use super::super::shots::PART;
use super::without_keys;
use crate::keys::{KeyProperty, value_at};
use crate::plan::box_keys::says_something;
use crate::plan::item_box::{item_box, keys_of};
use crate::plan::zooms::{Zoom, zooms_of};

/// The scale of a clip at rest may be off by this much.
const NEAR: f64 = 0.002;

/// A zoom with its moves.
pub(super) struct Part {
    pub from: Frame,
    pub to: Frame,
    growth: f64,
}

/// When a clip looks at a part of the picture, by the keys that it had when it was made.
#[derive(Default)]
pub(super) struct Parts {
    pub spans: Vec<Part>,
    keys: Vec<Keyframe>,
    rest: f64,
    fps: f64,
}

impl Part {
    fn of(zoom: &Zoom) -> Self {
        Self {
            from: zoom.from,
            to: zoom.to,
            growth: zoom.growth,
        }
    }

    fn has(&self, frame: Frame) -> bool {
        self.from <= frame && frame <= self.to
    }
}

impl Parts {
    pub fn of(item: &Item, media: &Media, canvas: &Canvas) -> Self {
        let mut zooms = zooms_of(item, Some(media), canvas);
        zooms.retain(|zoom| zoom.growth >= PART);
        Self {
            rest: zooms.first().map_or(1.0, |it| it.view.scale / it.growth),
            spans: zooms.iter().map(Part::of).collect(),
            keys: keys_of(item).to_vec(),
            fps: canvas.fps,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    pub fn reach(&self, frame: Frame) -> bool {
        self.spans.iter().any(|part| part.has(frame))
    }

    /// Whether some frame of the clip shows more than a part.
    pub fn leave_some_of(&self, item: &Item) -> bool {
        (0..item.duration as usize).any(|frame| !self.reach(frame as f64))
    }

    /// A move that a cut parted goes as far in one piece as in the next.
    pub fn go_on_in(&mut self, next: &mut Self, duration: Frame) {
        let ends = self.spans.last_mut().filter(|it| it.to >= duration - 1.0);
        let starts = next.spans.first_mut().filter(|it| it.from == 0.0);
        if let Some((one, other)) = ends.zip(starts) {
            let growth = one.growth.max(other.growth);
            one.growth = growth;
            other.growth = growth;
        }
    }

    /// How much of the way to a part the picture is, from 0 at rest to 1 there.
    pub fn share_at(&self, frame: Frame) -> f64 {
        let Some(part) = self.spans.iter().find(|part| part.has(frame)) else {
            return 0.0;
        };
        let scale = value_at(Some(&self.keys), KeyProperty::Scale, frame, self.fps);
        let growth = scale.unwrap_or(self.rest) / self.rest;
        match growth <= 1.0 + NEAR {
            true => 0.0,
            false => ((growth - 1.0) / (part.growth - 1.0)).min(1.0),
        }
    }

    /// Whether the clip is where it is without keys whenever it is as small as at rest.
    pub fn leave_from_rest(&self, item: &Item, media: &Media, canvas: &Canvas) -> bool {
        let still = item_box(&without_keys(item), Some(media), canvas, 0.0).own();
        let ends = self.spans.iter().flat_map(|part| [part.from, part.to]);
        let mut at_rest = ends.filter(|frame| self.share_at(*frame) == 0.0);
        at_rest.all(|frame| {
            let own = item_box(item, Some(media), canvas, frame).own();
            (own.x - still.x).abs() < 1.0 && (own.y - still.y).abs() < 1.0
        })
    }

    /// The clip as if it had no such zooms.
    pub fn taken_from(&self, item: &Item) -> Item {
        let mut keys = keys_of(item).to_vec();
        for key in keys.iter_mut().filter(|key| self.reach(key.frame)) {
            for property in [KeyProperty::X, KeyProperty::Y, KeyProperty::Scale] {
                property.clear(key);
            }
        }
        keys.retain(says_something);
        Item {
            keys: (!keys.is_empty()).then_some(keys),
            ..item.clone()
        }
    }
}

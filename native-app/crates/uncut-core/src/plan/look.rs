//! Edits that wait until the footage of a clip was looked at.

use std::ops::Range;

use uncut_model::Id;

use super::{Desk, GONE, Mark, Planned, TrackAsk, Tracked, TrackedFrame};
use crate::clip_box::Rect;
use crate::vision::{lead_at, steps_seen};

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Reframe {
        item: Id,
        zoom: Option<f64>,
    },
    Track(TrackAsk),
    /// Texts go behind whoever is in the clip under them.
    Behind(Vec<Id>),
}

/// What such an edit has to know.
#[derive(Clone, Debug, PartialEq)]
pub enum ToSee {
    /// Whoever a camera would follow, in these steps of the footage.
    Lead {
        media: Id,
        steps: Range<u32>,
    },
    Object {
        media: Id,
        mark: Mark,
    },
    /// Whether anybody shows at one of these seconds of the footage.
    People {
        media: Id,
        seconds: Vec<f64>,
    },
}

const NOBODY: &str = "Nobody is in the picture under that text, so it stays in front.";

#[derive(Clone, Debug, PartialEq)]
pub enum Sighted {
    Lead(Vec<(f64, Option<Rect>)>),
    /// The frames from the mark on.
    Object(f64, Vec<TrackedFrame>),
    People(bool),
}

impl Desk {
    pub fn to_see(&self, look: &Look) -> Result<ToSee, String> {
        let media_of = |item: &str| self.find(item).and_then(|spot| spot.item.media.clone());
        match look {
            Look::Reframe { item, zoom } => {
                self.check_reframe(item, *zoom)?;
                let spot = self.find(item).ok_or(GONE)?;
                let steps = steps_seen(self.project(), spot.track, spot.index);
                Ok(ToSee::Lead {
                    media: media_of(item).ok_or(GONE)?,
                    steps: steps.ok_or("That clip shows none of its video.")?,
                })
            }
            Look::Track(ask) => Ok(ToSee::Object {
                mark: self.mark_of(ask)?,
                media: media_of(&ask.target).ok_or(GONE)?,
            }),
            Look::Behind(texts) => {
                let (media, seconds) = self.seconds_behind(texts)?;
                Ok(ToSee::People { media, seconds })
            }
        }
    }

    pub fn plan_seen(&self, look: &Look, sighted: &Sighted) -> Planned<Tracked> {
        match (look, sighted) {
            (Look::Reframe { item, zoom }, Sighted::Lead(leads)) => {
                let plan = self.reframe(item, *zoom, |seconds| lead_at(leads, seconds))?;
                Ok(Tracked { plan, note: None })
            }
            (Look::Track(ask), Sighted::Object(start, frames)) => {
                self.track_item(ask, *start, frames)
            }
            (Look::Behind(_), Sighted::People(false)) => Err(NOBODY.into()),
            (Look::Behind(texts), Sighted::People(true)) => {
                let plan = self.put_texts_behind(texts)?;
                Ok(Tracked { plan, note: None })
            }
            _ => Err(GONE.into()),
        }
    }
}

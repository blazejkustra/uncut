//! Edits that wait until the footage of a clip was looked at or listened to.

use std::collections::HashMap;
use std::ops::Range;

use uncut_model::Id;

use super::{Desk, GONE, Mark, Planned, SameSounds, ShotStarts, TrackAsk, Tracked, TrackedFrame};
use crate::clip_box::Rect;
use crate::vision::steps_seen;

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Reframe {
        item: Id,
        zoom: Option<f64>,
    },
    Track(TrackAsk),
    /// Texts go behind whoever is in the clip under them.
    Behind(Vec<Id>),
    /// Clips are cut where their videos go on with another shot.
    SplitAtShots(Vec<Id>),
    /// Recordings of the same thing go to where they heard the same. `sound`: the one that is heard
    /// from then on.
    LineUp {
        items: Vec<Id>,
        sound: Option<Id>,
    },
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
    /// Where shots start in these videos, between these steps.
    Shots(Vec<(Id, Range<u32>)>),
    /// How the times of these recordings go with those of the first.
    Sounds(Vec<Id>),
}

const NOBODY: &str = "Nobody is in the picture under that text, so it stays in front.";

#[derive(Clone, Debug, PartialEq)]
pub enum Sighted {
    Lead {
        leads: Vec<(f64, Option<Rect>)>,
        starts: ShotStarts,
    },
    /// The frames from the mark on.
    Object(f64, Vec<TrackedFrame>),
    People(bool),
    Shots(HashMap<Id, ShotStarts>),
    Sounds(SameSounds),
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
            Look::SplitAtShots(items) => {
                let mut videos: Vec<(Id, Range<u32>)> = Vec::new();
                for clip in self.clips_with_shots(items)? {
                    let media = clip.item.media.clone().ok_or(GONE)?;
                    let steps = steps_seen(self.project(), clip.track, clip.index);
                    let steps = steps.ok_or("That clip shows none of its video.")?;
                    match videos.iter_mut().find(|(other, _)| *other == media) {
                        Some((_, all)) => {
                            *all = all.start.min(steps.start)..all.end.max(steps.end);
                        }
                        None => videos.push((media, steps)),
                    }
                }
                Ok(ToSee::Shots(videos))
            }
            Look::LineUp { items, .. } => self.sounds_to_hear(items).map(ToSee::Sounds),
        }
    }

    pub fn plan_seen(&self, look: &Look, sighted: &Sighted) -> Planned<Tracked> {
        match (look, sighted) {
            (Look::Reframe { item, zoom }, Sighted::Lead { leads, starts }) => {
                let plan = self.reframe(item, *zoom, leads, starts)?;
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
            (Look::SplitAtShots(items), Sighted::Shots(starts)) => {
                let plan = self.split_at_shots(items, starts)?;
                Ok(Tracked { plan, note: None })
            }
            (Look::LineUp { items, sound }, Sighted::Sounds(heard)) => {
                self.line_up_and_use(items, heard, sound.as_deref())
            }
            _ => Err(GONE.into()),
        }
    }
}

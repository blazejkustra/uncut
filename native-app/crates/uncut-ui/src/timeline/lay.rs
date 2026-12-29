//! Where things of the lanes are in the window.

use std::sync::Arc;

use gpui::{App, Bounds, Pixels, point, px, size};
use uncut_model::Id;

use super::board::Board;
use super::geometry::{Rows, Scale, clip_box};
use crate::agent::{Part, Whereabouts};
use crate::desk::Models;

/// Over the lanes, for what is about a time and no lane.
const TOP: f32 = 8.0;

/// How the lanes lie now. Places are counted from their upper left corner.
pub struct Lay {
    pub board: Arc<Board>,
    pub rows: Rows,
    pub scale: Scale,
    down: f32,
    pub room: (f32, f32),
    pub corner: (f32, f32),
}

impl Lay {
    pub fn now(models: &Models, cx: &App) -> Option<Self> {
        let board = models.session.read(cx).board()?;
        let stage = models.stage.read(cx);
        Some(Self {
            rows: stage.rows(&board),
            board,
            scale: stage.scale(),
            down: stage.scroll_y,
            room: (stage.width, stage.height),
            corner: stage.corner,
        })
    }

    fn middle(&self, lane: usize) -> f32 {
        let (top, height) = self.rows.get(lane);
        top + height / 2.0 - self.down
    }

    fn middle_of(&self, track: &str) -> Option<f32> {
        let lane = self.board.lanes.iter().position(|it| it.id() == track)?;
        Some(self.middle(lane))
    }

    fn of_item(&self, id: &str, part: Part) -> Option<(f32, f32)> {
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
    pub fn spot(&self, place: &Whereabouts) -> Option<(f32, f32)> {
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
            Whereabouts::Time(from, _) | Whereabouts::Picture(from, _) => {
                Some((self.scale.x(*from), TOP))
            }
            Whereabouts::Track(track) => Some((24.0, self.middle_of(track)?)),
            Whereabouts::Words { item, media, .. } => {
                let clip = |media: &Id| self.board.clips_with(media).next().map(|it| it.id());
                let item = item.as_deref().or_else(|| media.as_ref().and_then(clip))?;
                self.of_item(item, Part::Middle)
            }
            Whereabouts::Same | Whereabouts::Away => None,
        }
    }

    pub fn bounds_of(&self, id: &str) -> Option<Bounds<Pixels>> {
        let at = self.board.find(id)?;
        let clip = self.board.at(at);
        let row = self.rows.get(at.lane);
        let place = clip_box(row, &self.scale, clip.start, clip.duration);
        Some(Bounds::new(
            point(px(place.x), px(place.y - self.down)),
            size(px(place.w), px(place.h)),
        ))
    }

    /// Whether no clip lies in a part of the lanes.
    pub fn is_free(&self, (x, y): (f32, f32), (width, height): (f32, f32)) -> bool {
        let (from, until) = (self.scale.frame(x), self.scale.frame(x + width));
        let lanes = self.board.lanes.iter().enumerate();
        let mut crossed = lanes.filter(|(index, _)| {
            let (top, tall) = self.rows.get(*index);
            let top = top - self.down;
            top < y + height && top + tall > y
        });
        crossed.all(|(_, lane)| {
            let mut clips = lane.clips.iter();
            clips.all(|clip| clip.end() <= from || clip.start >= until)
        })
    }

    /// The left and the right end of a stretch, as far as it shows.
    pub fn stretch(&self, from: f64, until: f64) -> (f32, f32) {
        let left = self.scale.x(from).max(0.0);
        (left, self.scale.x(until).min(self.room.0).max(left))
    }
}

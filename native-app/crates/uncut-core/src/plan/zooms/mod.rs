//! Zooms to a part of the picture. A zoom is nothing but keys of X, Y and the scale: the picture
//! moves in, stays and moves out, so whatever keys do that count as one, whoever made them.

mod keys;
mod part;

use uncut_compat::number::round;
use uncut_model::{Canvas, Frame, Item, ItemType, KeyEase, Keyframe, Media, MediaKind, Transform};

use self::keys::{place_frames, rest_of, with_zooms, without, zooms_in};
pub use self::part::View;
use self::part::{Lying, growing, view_at};
use super::box_keys::set_keys;
use super::desk::Spot;
use super::fields::Fields;
use super::item_box::{keys_of, transform_field};
use super::{Desk, GONE, Plan, Planned};
use crate::clip_box::{Rect, Size};

/// The seconds of a zoom that nobody gave a length.
const MOVE: f64 = 0.7;
const HOLD: f64 = 2.5;
/// A shorter hold isn't worth moving out again before the clip ends.
const SHORT_HOLD: f64 = 1.0;
/// The least seconds that a zoom stays, and that the picture has to stay for a zoom.
const LEAST_HOLD: f64 = 0.2;

const NOT_A_CLIP: &str = "Select a video or a picture to zoom to a part of it.";
const A_SEQUENCE: &str = "A sequence can't zoom. Open it and zoom a clip in it.";
const ALL_OF_IT: &str = "That is the whole picture. Draw a smaller part to zoom to it.";
const ZOOM_GONE: &str = "That zoom isn't there any more.";

/// Frames count from the clip's start.
#[derive(Clone, Debug, PartialEq)]
pub struct Zoom {
    /// The picture starts to move in, has arrived, starts to move on, and is back or at the next
    /// zoom.
    pub from: Frame,
    pub held: Frame,
    pub until: Frame,
    pub to: Frame,
    /// Where the clip is while it holds, and how much larger than without the zoom.
    pub view: View,
    pub growth: f64,
    /// It moves on to the next zoom without going out.
    pub is_touching: bool,
    into: KeyEase,
    out: KeyEase,
    /// How long it takes to move out, when it does.
    leaves: Frame,
}

impl Zoom {
    /// Where it ends for whoever looks at the clip: the next one starts there when they touch.
    pub fn end(&self) -> Frame {
        if self.is_touching {
            self.until
        } else {
            self.to
        }
    }
}

/// What to use in place of the usual frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ZoomTimes {
    pub into: Option<Frame>,
    pub hold: Option<Frame>,
    pub out: Option<Frame>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomEdge {
    Start,
    End,
}

/// The zooms of a clip, in order.
pub fn zooms_of(item: &Item, media: Option<&Media>, canvas: &Canvas) -> Vec<Zoom> {
    let keys = keys_of(item);
    if item.item_type != ItemType::Clip || place_frames(keys).is_empty() {
        return Vec::new();
    }
    let look = |keys: &[Keyframe], frame| look_at(item, media, canvas, keys, frame);
    let own = look(&[], 0.0).scale;
    let row = Row::new(item.duration, canvas.fps);
    zooms_in(keys, &row, own, |frame| look(keys, frame))
}

/// Where a clip is at one of its frames with other keys.
fn look_at(
    item: &Item,
    media: Option<&Media>,
    canvas: &Canvas,
    keys: &[Keyframe],
    frame: Frame,
) -> View {
    let rest = Transform::new();
    let transform = item.transform.as_ref().unwrap_or(&rest);
    view_at(
        transform,
        keys,
        media.and_then(Size::of_media),
        canvas,
        frame,
    )
}

/// The clip that zooms lie in, and the usual frames of theirs.
struct Row {
    duration: Frame,
    moving: Frame,
    least: Frame,
}

impl Row {
    fn new(duration: Frame, fps: f64) -> Self {
        Self {
            duration,
            moving: round(MOVE * fps).max(1.0),
            least: round(LEAST_HOLD * fps).max(1.0),
        }
    }

    fn last(&self) -> Frame {
        self.duration - 1.0
    }

    /// Each zoom goes out, on to the next one when there's no time for that, or stays until the
    /// clip ends.
    fn settle(&self, zooms: &mut [Zoom]) {
        for index in 0..zooms.len() {
            let next = zooms.get(index + 1).map(|next| (next.from, next.held));
            let zoom = &mut zooms[index];
            zoom.to = zoom.until + zoom.leaves;
            zoom.is_touching = false;
            match next {
                Some((from, held)) if from < zoom.to => {
                    zoom.until = from;
                    zoom.to = held;
                    zoom.is_touching = true;
                }
                None if zoom.to > self.last() => {
                    zoom.until = self.duration;
                    zoom.to = self.duration;
                }
                _ => {}
            }
        }
    }
}

/// A clip that can zoom, with the zooms it has.
struct Zooming<'a> {
    desk: &'a Desk,
    spot: Spot<'a>,
    media: &'a Media,
    zooms: Vec<Zoom>,
    row: Row,
}

impl<'a> Zooming<'a> {
    fn of(desk: &'a Desk, item: &str) -> Result<Self, String> {
        let spot = desk.find(item).ok_or(GONE)?;
        if spot.item.sequence.is_some() {
            return Err(A_SEQUENCE.into());
        }
        let media = desk.media_of(spot.item);
        let media = media.filter(|media| media.kind != MediaKind::Audio);
        let media = media.filter(|_| spot.item.item_type == ItemType::Clip);
        let media = media.ok_or(NOT_A_CLIP)?;
        spot.check_unlocked()?;
        let row = Row::new(spot.item.duration, desk.fps());
        Ok(Self {
            zooms: zooms_of(spot.item, Some(media), desk.canvas()),
            desk,
            spot,
            media,
            row,
        })
    }

    fn look(&self, keys: &[Keyframe], frame: Frame) -> View {
        let canvas = self.desk.canvas();
        look_at(self.spot.item, Some(self.media), canvas, keys, frame)
    }

    /// Where the clip is at a frame without its zooms.
    fn rest_at(&self, frame: Frame) -> View {
        let keys = keys_of(self.spot.item);
        let bare = without(keys, &self.zooms);
        let by_zooms = || rest_of(keys, &self.zooms, |frame| self.look(keys, frame));
        let rest = place_frames(&bare).is_empty().then(by_zooms).flatten();
        rest.unwrap_or_else(|| self.look(&bare, frame))
    }

    fn lying(&self, local: Frame) -> Result<Lying, String> {
        let canvas = self.desk.canvas();
        let rest = (self.rest_at(local), local);
        Lying::new(self.spot.item, Some(self.media), canvas, rest)
    }

    fn zoom(&self, index: usize) -> Planned<&Zoom> {
        self.zooms.get(index).ok_or_else(|| ZOOM_GONE.to_owned())
    }

    /// Where a zoom may start: the one before it has to hold for a moment.
    fn earliest(&self, index: usize) -> Frame {
        let before = index.checked_sub(1).map(|index| &self.zooms[index]);
        before.map_or(0.0, |before| before.held + self.row.least)
    }

    /// The frame of the clip for one of the timeline.
    fn within(&self, frame: Frame) -> Frame {
        let local = round(frame - self.spot.start);
        local.min(self.row.last()).max(0.0)
    }

    fn change(&self, zooms: &[Zoom], summary: &str) -> Planned {
        if zooms == self.zooms {
            return Ok(Plan::default());
        }
        let item = self.spot.item;
        let keys = with_zooms(keys_of(item), &self.zooms, zooms, |frame| {
            self.rest_at(frame)
        });
        let mut set = set_keys(Fields::new(), &keys);
        let mut transform = growing(item, Some(self.media), self.desk.canvas())?;
        if place_frames(&keys).is_empty() {
            let rest = self.rest_at(0.0);
            if !rest.is_like(&self.look(&[], 0.0)) {
                transform.x = Some(rest.x);
                transform.y = Some(rest.y);
                transform.scale = Some(rest.scale);
            }
        }
        if item.transform.as_ref() != Some(&transform) {
            let (key, transform) = transform_field(transform);
            set = set.value(&key, transform);
        }
        self.desk.update(&item.id, set, summary.to_owned())
    }

    /// A zoom that starts at a frame and may last until another.
    fn timed(&self, from: Frame, limit: Frame, asked: &ZoomTimes, view: View) -> Planned<Zoom> {
        let room = limit - from;
        if room < 2.0 * self.row.least {
            return Err(
                "There is no time for a zoom here. Move the playhead back a little.".into(),
            );
        }
        let fps = self.desk.fps();
        let into = asked.into.unwrap_or(self.row.moving);
        let into = into.min((room * 0.6).floor());
        let leaves = asked.out.unwrap_or(self.row.moving).max(1.0);
        let usual = || {
            let hold = round(HOLD * fps);
            let left = room - 1.0 - into - leaves;
            match left >= round(SHORT_HOLD * fps) {
                true => hold.min(left),
                false => hold,
            }
        };
        let held = from + into;
        let hold = asked.hold.unwrap_or_else(usual).max(self.row.least);
        let until = (held + hold).min(limit);
        Ok(Zoom {
            from,
            held,
            until,
            to: until + leaves,
            view,
            growth: view.scale / self.rest_at(from).scale,
            is_touching: false,
            into: KeyEase::InOut,
            out: KeyEase::InOut,
            leaves,
        })
    }

    /// The zooms with one to this place from a frame on.
    fn with_zoom(&self, local: Frame, view: View, times: &ZoomTimes) -> Planned<Vec<Zoom>> {
        let mut zooms = self.zooms.clone();
        let mut index = zooms.iter().take_while(|zoom| zoom.end() <= local).count();
        let inside = zooms.get_mut(index).filter(|zoom| zoom.from <= local);
        if let Some(zoom) = inside {
            let is_new = local < zoom.held + self.row.least;
            if is_new && *times == ZoomTimes::default() {
                zoom.view = view;
                zoom.growth = view.scale / self.rest_at(zoom.from).scale;
                return Ok(zooms);
            }
            if is_new {
                zooms.remove(index);
            } else {
                zoom.until = local;
                index += 1;
            }
        }
        let limit = zooms.get(index).map_or(self.row.duration, |next| next.from);
        let zoom = self.timed(local, limit, times, view)?;
        zooms.insert(index, zoom);
        Ok(zooms)
    }
}

impl Desk {
    fn canvas(&self) -> &Canvas {
        &self.project().canvas
    }

    pub fn zooms(&self, item: &Item) -> Vec<Zoom> {
        zooms_of(item, self.media_of(item), self.canvas())
    }

    /// Why no zoom can be made on an item.
    pub fn check_zoom(&self, item: &str) -> Result<(), String> {
        let zooming = Zooming::of(self, item)?;
        growing(zooming.spot.item, Some(zooming.media), self.canvas()).map(drop)
    }

    /// The part of the canvas that a zoom to a drawn one shows: with the canvas's shape, and only
    /// where there is picture.
    pub fn part_to_zoom(&self, item: &str, frame: Frame, drawn: &Rect) -> Result<Rect, String> {
        let zooming = Zooming::of(self, item)?;
        let local = zooming.within(frame);
        Ok(zooming.lying(local)?.nearest(drawn))
    }

    /// The part that the zoom of a clip shows at a frame.
    pub fn zoomed_part(&self, item: &str, frame: Frame) -> Option<Rect> {
        let zooming = Zooming::of(self, item).ok()?;
        let local = round(frame - zooming.spot.start);
        let zoom = zooming.zooms.iter();
        let zoom = zoom
            .rev()
            .find(|zoom| zoom.from <= local && local <= zoom.end())?;
        Some(zooming.lying(zoom.from).ok()?.part_of(&zoom.view))
    }

    /// Zooms to a part of the canvas from a frame on. In a zoom that already holds it moves on
    /// from there, and in one that only starts it aims that one anew.
    pub fn zoom_to(&self, item: &str, frame: Frame, part: &Rect, times: &ZoomTimes) -> Planned {
        let zooming = Zooming::of(self, item)?;
        let local = zooming.within(frame);
        let lying = zooming.lying(local)?;
        let part = lying.nearest(part);
        if lying.is_all(&part) {
            return Err(ALL_OF_IT.into());
        }
        let mut zooms = zooming.with_zoom(local, lying.view_of(&part), times)?;
        zooming.row.settle(&mut zooms);
        zooming.change(&zooms, "Zoom to a part of the picture")
    }

    /// Plays a zoom earlier or later, as long as it is.
    pub fn move_zoom(&self, item: &str, index: usize, by: Frame) -> Planned {
        let zooming = Zooming::of(self, item)?;
        let (row, zoom) = (&zooming.row, zooming.zoom(index)?);
        let earliest = zooming.earliest(index);
        let next = zooming.zooms.get(index + 1);
        let latest = match next {
            Some(next) => zoom.from + next.from - zoom.until,
            None if zoom.to == zoom.until => zoom.from,
            None => zoom.from + row.last() - zoom.to,
        };
        let by = round(by).min(latest - zoom.from).max(earliest - zoom.from);
        if by == 0.0 {
            return Ok(Plan::default());
        }
        let mut zooms = zooming.zooms.clone();
        zooms[index].from += by;
        zooms[index].held += by;
        zooms[index].until += by;
        row.settle(&mut zooms);
        zooming.change(&zooms, "Move a zoom")
    }

    /// Lets a zoom start or end at another frame of the clip. How fast it moves stays.
    pub fn stretch_zoom(&self, item: &str, index: usize, edge: ZoomEdge, to: Frame) -> Planned {
        let zooming = Zooming::of(self, item)?;
        let (row, to) = (&zooming.row, round(to));
        let mut zooms = zooming.zooms.clone();
        let zoom = zooms.get_mut(index).ok_or(ZOOM_GONE)?;
        let next = zooming.zooms.get(index + 1).map(|next| next.from);
        match edge {
            ZoomEdge::Start => {
                let into = match zoom.held - zoom.from {
                    0.0 => row.moving,
                    into => into,
                };
                let latest = zoom.until - row.least - into;
                let from = to.min(latest).max(zooming.earliest(index));
                if from != zoom.from {
                    zoom.from = from;
                    zoom.held = from + into;
                }
            }
            ZoomEdge::End if to == zoom.end() => {}
            ZoomEdge::End => {
                let stays = match next {
                    Some(next) => to > next,
                    None => to >= row.last(),
                };
                let until = match stays {
                    true => next.unwrap_or(row.duration),
                    false => to - zoom.leaves,
                };
                zoom.until = until.max(zoom.held + row.least);
            }
        }
        row.settle(&mut zooms);
        zooming.change(&zooms, "Change the length of a zoom")
    }

    /// The clip as it is without its zooms.
    pub fn remove_zooms(&self, item: &str) -> Planned {
        Zooming::of(self, item)?.change(&[], "Remove the zooms")
    }

    pub fn remove_zoom(&self, item: &str, index: usize) -> Planned {
        let zooming = Zooming::of(self, item)?;
        zooming.zoom(index)?;
        let mut zooms = zooming.zooms.clone();
        zooms.remove(index);
        zooming.row.settle(&mut zooms);
        zooming.change(&zooms, "Remove a zoom")
    }
}

#[cfg(test)]
mod tests;

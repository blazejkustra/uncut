//! The volume line on a sound and the handles of its fades: what is under the pointer and what a
//! drag of it does.

use gpui::{Bounds, Modifiers, PathBuilder, Window, fill, point, px, size};

use super::board::{Board, Clip, Lane, LaneKind};
use super::geometry::{Box, Edge, FLAT_BELOW, NAME_STRIP, Scale, Target, clip_box};
use super::loudness::{decibels_at, decibels_of, level_of};
use super::overlay::Overlay;
use super::plan::{Fade, Plan, Planned, set_fade, set_volume};
use crate::number;
use crate::theme;

/// A sound narrower than this has no line to take hold of.
const LEAST_WIDTH: f32 = 48.0;
const LINE_REACH: f32 = 4.0;
const KEY_REACH: f32 = 7.0;
/// Where a fade's handle lies while there is no fade: past the edge that trims.
const HANDLE_IN: f32 = 14.0;
const HANDLE_DOWN: f32 = 5.0;
const HANDLE: f32 = 8.0;
/// The line stays at 0 dB this many decibels around it.
const ZERO_PULL: f64 = 0.75;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// The volume of the whole sound.
    Line,
    /// A key, counted in time order.
    Key(usize),
    Fade(Edge),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hold {
    pub id: String,
    pub part: Part,
    /// The frame of the item and the decibels, or the length of the fade.
    before: (f64, f64),
    /// How far the line goes from the loudest to the quietest.
    height: f32,
    pub words: String,
}

fn body(place: &Box) -> Box {
    Box {
        y: place.y + NAME_STRIP,
        h: place.h - NAME_STRIP,
        ..*place
    }
}

fn has_line(lane: &Lane, place: &Box) -> bool {
    lane.kind == LaneKind::Sound && place.h >= FLAT_BELOW && place.w >= LEAST_WIDTH
}

fn y_of(body: &Box, db: f64) -> f32 {
    body.y + body.h * level_of(db) as f32
}

fn fade_of(clip: &Clip, edge: Edge) -> f64 {
    let fade = match edge {
        Edge::Start => clip.item.fade_in,
        Edge::End => clip.item.fade_out,
    };
    fade.unwrap_or(0.0)
}

/// The middle of a fade's handle.
fn handle_of(clip: &Clip, edge: Edge, body: &Box, scale: &Scale) -> (f32, f32) {
    let length = (fade_of(clip, edge) * scale.per_frame) as f32;
    let inside = length.max(HANDLE_IN).min(body.w / 2.0);
    let x = match edge {
        Edge::Start => body.x + inside,
        Edge::End => body.x + body.w - inside,
    };
    (x, body.y + HANDLE_DOWN)
}

fn keys_of(clip: &Clip) -> Vec<(usize, f64, f64)> {
    let mut keys: Vec<_> = clip.item.gain_keys.iter().flatten().collect();
    keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    let own = clip.item.gain_db.unwrap_or(0.0);
    let keys = keys.into_iter().enumerate();
    keys.map(|(index, key)| (index, key.frame, own + key.db))
        .collect()
}

/// The part of a sound's line under a point.
pub fn part_at(
    lane: &Lane,
    clip: &Clip,
    row: (f32, f32),
    scale: &Scale,
    (x, y): (f32, f32),
) -> Option<Part> {
    let place = clip_box(row, scale, clip.start, clip.duration);
    let is_free = !lane.is_locked() && !clip.is_locked();
    if !is_free || !has_line(lane, &place) || y < place.y + NAME_STRIP - 3.0 {
        return None;
    }
    let body = body(&place);
    let near = |at: (f32, f32), reach: f32| (at.0 - x).abs() <= reach && (at.1 - y).abs() <= reach;
    let mut edges = [Edge::Start, Edge::End].into_iter();
    if let Some(edge) = edges.find(|edge| near(handle_of(clip, *edge, &body, scale), KEY_REACH)) {
        return Some(Part::Fade(edge));
    }
    let keys = keys_of(clip).into_iter();
    let mut keys = keys.map(|(index, frame, db)| {
        let at = (scale.x(clip.start + frame), y_of(&body, db));
        (index, at)
    });
    if let Some((index, _)) = keys.find(|(_, at)| near(*at, KEY_REACH)) {
        return Some(Part::Key(index));
    }
    let is_past_edges = x > body.x + 8.0 && x < body.x + body.w - 8.0;
    let line = y_of(&body, decibels_at(&clip.item, scale.frame(x) - clip.start));
    (is_past_edges && (line - y).abs() <= LINE_REACH).then_some(Part::Line)
}

fn stepped(db: f64, is_free: bool) -> f64 {
    let db = (db * 2.0).round() / 2.0;
    match db.abs() <= ZERO_PULL && !is_free {
        true => 0.0,
        false => db.clamp(-60.0, 12.0),
    }
}

impl Hold {
    pub fn new(clip: &Clip, part: Part, row: (f32, f32), scale: &Scale) -> Self {
        let place = clip_box(row, scale, clip.start, clip.duration);
        let before = match part {
            Part::Line => (0.0, clip.item.gain_db.unwrap_or(0.0)),
            Part::Key(index) => {
                let key = keys_of(clip).get(index).copied();
                key.map_or((0.0, 0.0), |(_, frame, db)| (frame, db))
            }
            Part::Fade(edge) => (fade_of(clip, edge), 0.0),
        };
        Self {
            id: clip.item.id.clone(),
            part,
            before,
            height: body(&place).h,
            words: String::new(),
        }
    }

    /// The edit after the pointer went this many frames across and points down.
    pub fn plan(
        &mut self,
        board: &Board,
        (frames, down): (f64, f32),
        modifiers: &Modifiers,
    ) -> Planned {
        let (frame, db) = self.before;
        let loudness = || {
            let level = level_of(db) + f64::from(down / self.height);
            stepped(decibels_of(level), modifiers.platform)
        };
        match self.part {
            Part::Line => {
                let db = loudness();
                self.words = number::decibels(db);
                set_volume(board, &self.id, db)
            }
            Part::Key(index) => {
                let db = if modifiers.shift { db } else { loudness() };
                self.words = number::decibels(db);
                let frame = frame + frames;
                let desk = board.desk();
                desk.move_volume_key(&self.id, index, frame, db)
                    .map(Plan::from)
            }
            Part::Fade(edge) => {
                let (fade, longer, name) = match edge {
                    Edge::Start => (Fade::In, frames, "Fade in"),
                    Edge::End => (Fade::Out, -frames, "Fade out"),
                };
                let length = (frame + longer).round().max(0.0);
                let kept = board.clip(&self.id).map_or(length, |clip| {
                    let other = match edge {
                        Edge::Start => Edge::End,
                        Edge::End => Edge::Start,
                    };
                    length.min(clip.duration - fade_of(clip, other))
                });
                self.words = format!("{name} {}", number::seconds(kept / board.fps));
                set_fade(board, &self.id, fade, length)
            }
        }
    }
}

/// A key where the line was clicked, at the volume it has there.
pub fn add_key(board: &Board, id: &str, frame: f64) -> Planned {
    let clip = board
        .clip(id)
        .ok_or("That item isn't in the project any more.")?;
    let local = (frame - clip.start).round();
    let desk = board.desk();
    desk.add_volume_key(id, local, None).map(Plan::from)
}

impl Overlay<'_> {
    /// The handles on the sound under the pointer, with the one that would be taken lit.
    pub fn sound_handles(&self, board: &Board, target: Option<&Target>, window: &mut Window) {
        let (at, lit) = match target {
            Some(Target::Sound { lane, clip, part }) => ((*lane, *clip), Some(*part)),
            Some(Target::Clip { lane, clip }) => ((*lane, *clip), None),
            _ => return,
        };
        let Some(lane) = board.lanes.get(at.0) else {
            return;
        };
        let Some(clip) = lane.clips.get(at.1) else {
            return;
        };
        let place = clip_box(self.rows.get(at.0), &self.scale, clip.start, clip.duration);
        if !has_line(lane, &place) || lane.is_locked() || clip.is_locked() {
            return;
        }
        let body = body(&place);
        for edge in [Edge::Start, Edge::End] {
            let (x, y) = handle_of(clip, edge, &body, &self.scale);
            let is_lit = lit == Some(Part::Fade(edge));
            let side = if is_lit { HANDLE + 2.0 } else { HANDLE };
            let dot = self.placed(Box {
                x: x - side / 2.0,
                y: y - side / 2.0,
                w: side,
                h: side,
            });
            let colour = if is_lit { theme::ACCENT } else { theme::WHITE };
            window.paint_quad(fill(dot, theme::faded(0x000000, 0.6)).corner_radii(px(6.0)));
            let inner = Bounds::centered_at(dot.center(), size(px(side - 2.0), px(side - 2.0)));
            window.paint_quad(fill(inner, colour).corner_radii(px(6.0)));
        }
        if lit == Some(Part::Line) {
            self.lit_line(clip, &body, window);
        }
    }

    fn lit_line(&self, clip: &Clip, body: &Box, window: &mut Window) {
        let frames = keys_of(clip).into_iter().map(|(_, frame, _)| frame);
        let frames = std::iter::once(0.0).chain(frames).chain([clip.duration]);
        let place = |local: f64| {
            let x = self
                .scale
                .x(clip.start + local)
                .clamp(body.x, body.x + body.w);
            let y = y_of(body, decibels_at(&clip.item, local)) - self.scroll_y;
            self.area.origin + point(px(x), px(y))
        };
        let mut line = PathBuilder::stroke(px(2.0));
        for (index, local) in frames.enumerate() {
            match index {
                0 => line.move_to(place(local)),
                _ => line.line_to(place(local)),
            }
        }
        if let Ok(line) = line.build() {
            window.paint_path(line, theme::ACCENT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::board::tests::sample;
    use super::*;

    const ROW: (f32, f32) = (0.0, 64.0);
    const SCALE: Scale = Scale {
        per_frame: 4.0,
        scroll: 0.0,
    };

    fn voice(board: &Board) -> (&Lane, &Clip) {
        let at = board.find("s").unwrap();
        (&board.lanes[at.lane], board.at(at))
    }

    fn after(board: &Board, plan: Planned) -> Board {
        Board::new(&plan.unwrap().made(board).unwrap())
    }

    #[test]
    fn a_click_adds_a_key_and_a_drag_moves_it() {
        let board = sample();
        let (lane, clip) = voice(&board);
        let body = body(&clip_box(ROW, &SCALE, clip.start, clip.duration));
        let on_line = (SCALE.x(50.0), y_of(&body, 0.0));
        assert_eq!(part_at(lane, clip, ROW, &SCALE, on_line), Some(Part::Line));
        let keyed = after(&board, add_key(&board, "s", 50.0));
        let (lane, clip) = voice(&keyed);
        let part = part_at(lane, clip, ROW, &SCALE, on_line).unwrap();
        assert_eq!(part, Part::Key(0));
        let mut held = Hold::new(clip, part, ROW, &SCALE);
        let down = (y_of(&body, -12.0) - on_line.1, 10.0);
        let plan = held.plan(&keyed, (down.1, down.0), &Modifiers::default());
        let moved = after(&keyed, plan);
        let key = moved.clip("s").unwrap().item.gain_keys.as_ref().unwrap()[0].clone();
        assert_eq!((key.frame, key.db), (60.0, -12.0));
    }

    #[test]
    fn the_corner_handles_set_fades() {
        let board = sample();
        let (lane, clip) = voice(&board);
        let body = body(&clip_box(ROW, &SCALE, clip.start, clip.duration));
        let handle = handle_of(clip, Edge::End, &body, &SCALE);
        let part = part_at(lane, clip, ROW, &SCALE, handle).unwrap();
        let mut held = Hold::new(clip, part, ROW, &SCALE);
        let plan = held.plan(&board, (-15.0, 0.0), &Modifiers::default());
        assert_eq!(held.words, "Fade out 0.50 s");
        let faded = after(&board, plan);
        assert_eq!(faded.clip("s").unwrap().item.fade_out, Some(15.0));
    }
}

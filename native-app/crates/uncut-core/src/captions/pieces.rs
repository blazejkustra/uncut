//! Captions that were split or trimmed stay over the speech they stood over when an edit moves it.

use std::collections::HashSet;
use std::sync::Arc;

use uncut_compat::number::round;
use uncut_model::timeline::resolve_starts;
use uncut_model::{Frame, Id, Item, ItemType, Keyframe, Project, Track};

use super::cover::{covers_film, film_end};
use crate::arrange::is_timed_alike;
use crate::edit::{Actor, section_problem};
use crate::nesting::{NESTED, flatten_sequences};

type Span = (Frame, Frame);

/// An item that is heard or seen under captions, with its start.
#[derive(Clone, Copy)]
struct Shot<'a> {
    item: &'a Item,
    start: Frame,
}

/// A stretch of a shot under one piece of the captions, or under none, before an edit and after it.
#[derive(Clone, Copy)]
struct Part<'a> {
    piece: Option<usize>,
    before: Span,
    after: Span,
    old: Shot<'a>,
    now: Shot<'a>,
}

/// The project after an edit, with the pieces of captions moved along with what they stood over. A
/// piece goes when all of that is gone and there is other film. Those the edit itself changed stay as it left them.
pub(super) fn with_following_pieces(before: &Arc<Project>, after: &mut Project) {
    if !has_pieces(after) {
        return;
    }
    let flat_after = flatten_sequences(&Arc::new(after.clone()));
    let (Ok(flat_before), Ok(flat_after)) = (flatten_sequences(before), flat_after) else {
        return;
    };
    for lane in 0..after.tracks.len() {
        if after.tracks[lane].locked != Some(true)
            && let Some(items) = moved_items(&flat_before, &flat_after, &after.tracks[lane])
        {
            let mut moved = after.clone();
            Arc::make_mut(&mut moved.tracks[lane]).items = items;
            if keeps_locked_sections(before, &moved) || !keeps_locked_sections(before, after) {
                *after = moved;
            }
        }
    }
}

fn keeps_locked_sections(before: &Arc<Project>, after: &Project) -> bool {
    let has_sections = before.sections.iter().flatten().next().is_some();
    let problem = || section_problem(before, &Arc::new(after.clone()), Actor::User);
    !has_sections || matches!(problem(), Ok(None))
}

fn has_pieces(project: &Project) -> bool {
    let mut items = project.tracks.iter().flat_map(|track| &track.items);
    items.any(|item| item.item_type == ItemType::Captions && !covers_film(project, item))
}

/// The items of a track with its pieces moved. None when they all stay.
fn moved_items(before: &Project, after: &Project, track: &Track) -> Option<Vec<Arc<Item>>> {
    let mut pieces: Vec<_> = track.items.iter().collect();
    pieces.retain(|item| is_piece(before, item));
    pieces.sort_by(|one, other| span_of(one).0.total_cmp(&span_of(other).0));
    let first = pieces.first()?;
    let (shots, now) = (shots_under(&pieces, before), shots_under(&pieces, after));
    let is_same = |(old, now): (&Shot, &Shot)| {
        old.start == now.start && old.item.id == now.item.id && is_timed_alike(old.item, now.item)
    };
    if shots.len() == now.len() && shots.iter().zip(&now).all(is_same) {
        return None;
    }
    let any_track = first.any_track == Some(true);
    let spans: Vec<_> = pieces.iter().map(|piece| span_of(piece)).collect();
    let parts = parts_of(&spans, &shots, &now);
    if parts.is_empty() {
        return None;
    }
    let film = Film {
        left: (0..spans.len())
            .map(|piece| left_of(piece, &parts))
            .collect(),
        parts,
        shots,
        spans,
        end_before: film_end(before, any_track),
        end_after: film_end(after, any_track),
    };
    let others = track.items.iter();
    let others = others.filter(|item| pieces.iter().all(|piece| piece.id != item.id));
    let others: Vec<_> = others.map(|item| span_of(item)).collect();
    let places = film.places(&others);
    let moved = |item: &Arc<Item>| {
        let index = pieces.iter().position(|piece| piece.id == item.id);
        let Some(index) = index else {
            return Some(Arc::clone(item));
        };
        let moved = film.moved(index, item, places[index]?);
        Some(match moved == **item {
            true => Arc::clone(item),
            false => Arc::new(moved),
        })
    };
    Some(track.items.iter().filter_map(moved).collect())
}

/// Whether these are captions of a part of the film which the edit itself left alone.
fn is_piece(before: &Project, item: &Item) -> bool {
    let mut old = before.tracks.iter().flat_map(|track| &track.items);
    let is_left_alone = |old: &Arc<Item>| {
        old.id == item.id
            && old.start == item.start
            && old.duration == item.duration
            && !covers_film(before, old)
    };
    item.item_type == ItemType::Captions && item.locked != Some(true) && old.any(is_left_alone)
}

fn span_of(item: &Item) -> Span {
    let start = item.start.unwrap_or(0.0);
    (start, start + item.duration)
}

/// What the words of the pieces are heard in, by start: the main track, or all that sounds of their
/// media.
fn shots_under<'a>(pieces: &[&Arc<Item>], project: &'a Project) -> Vec<Shot<'a>> {
    let any_track = pieces[0].any_track == Some(true);
    let media: HashSet<_> = pieces
        .iter()
        .flat_map(|piece| piece.captioned_media())
        .collect();
    let sounds = |item: &Item| {
        matches!(item.item_type, ItemType::Clip | ItemType::Audio)
            && item.mute != Some(true)
            && item.media.as_deref().is_some_and(|id| media.contains(id))
    };
    let starts = resolve_starts(&project.tracks);
    let tracks = project.tracks.iter();
    let tracks = tracks.filter(|track| any_track || track.is_main());
    let items = tracks.flat_map(|track| &track.items);
    let mut shots: Vec<_> = items
        .filter(|item| !any_track || sounds(item))
        .map(|item| Shot {
            item,
            start: starts.get(item.id.as_str()).copied().unwrap_or(0.0),
        })
        .collect();
    shots.sort_by(|one, other| one.start.total_cmp(&other.start));
    shots
}

impl Shot<'_> {
    fn end(&self) -> Frame {
        self.start + self.item.duration
    }

    fn source_at(&self, frame: Frame) -> f64 {
        self.item.in_frame.unwrap_or(0.0) + self.item.source_frames(frame - self.start)
    }

    fn sources(&self) -> Span {
        (self.source_at(self.start), self.source_at(self.end()))
    }

    /// Where what played at a frame of this shot plays now, inside the other or beyond its ends. A
    /// slipped shot counts as the same: its captions stay, as titles do, and show the other words.
    fn frame_in(&self, now: &Shot, frame: Frame) -> Frame {
        let (old, new) = (self.item, now.item);
        let has_same_pace = old.speed == new.speed && old.speed_keys == new.speed_keys;
        let is_slipped = old.duration == new.duration;
        if has_same_pace && (is_slipped || old.in_frame == new.in_frame) {
            return now.start + frame - self.start;
        }
        let source = self.source_at(frame) - new.in_frame.unwrap_or(0.0);
        now.start + round(new.local_frame(source))
    }

    /// Whether the other is this shot after an edit, or a part that was cut off it.
    fn goes_on_as(&self, now: &Shot, old: &[Shot], new: &[Shot]) -> bool {
        let is_known = |shots: &[Shot], id: &Id| shots.iter().any(|shot| shot.item.id == *id);
        if self.item.id == now.item.id || is_nested(&self.item.id, &now.item.id) {
            return true;
        }
        if is_known(old, &now.item.id)
            || self.item.media.is_none()
            || self.item.media != now.item.media
            || self.item.item_type != now.item.item_type
        {
            return false;
        }
        let (own, other) = (self.sources(), now.sources());
        let rest = new.iter().find(|shot| shot.item.id == self.item.id);
        let is_apart = rest.is_none_or(|rest| {
            let rest = rest.sources();
            other.0 >= rest.1 - 1.0 || other.1 <= rest.0 + 1.0
        });
        is_apart && other.0 >= own.0 - 1.0 && other.1 <= own.1 + 1.0
    }
}

/// Whether one of the items came to be in a sequence, or out of it, as the other.
fn is_nested(one: &str, other: &str) -> bool {
    let is_inside = |inside: &str, out: &str| {
        let owner = inside.strip_suffix(out);
        owner.is_some_and(|owner| owner.ends_with(NESTED))
    };
    is_inside(one, other) || is_inside(other, one)
}

/// The shots before an edit, each cut where a piece starts or ends, with where that part is now. What
/// is gone has no part.
fn parts_of<'a>(spans: &[Span], old: &[Shot<'a>], new: &[Shot<'a>]) -> Vec<Part<'a>> {
    let mut parts = Vec::new();
    for shot in old {
        let going_on = new.iter().filter(|now| shot.goes_on_as(now, old, new));
        for now in going_on {
            for before in cut_at_edges((shot.start, shot.end()), spans) {
                let inside = |frame| shot.frame_in(now, frame).clamp(now.start, now.end());
                let from = match before.0 == shot.start {
                    true => now.start,
                    false => inside(before.0),
                };
                let to = match before.1 == shot.end() {
                    true => now.end(),
                    false => inside(before.1),
                };
                if from < to {
                    parts.push(Part {
                        piece: spans
                            .iter()
                            .position(|span| span.0 <= before.0 && before.1 <= span.1),
                        before,
                        after: (from, to),
                        old: *shot,
                        now: *now,
                    });
                }
            }
        }
    }
    parts.sort_by(|one, other| one.after.0.total_cmp(&other.after.0));
    parts
}

/// A span in the stretches that lie between the edges of others.
fn cut_at_edges(span: Span, others: &[Span]) -> Vec<Span> {
    let edges = others.iter().flat_map(|(from, to)| [*from, *to]);
    let mut edges: Vec<_> = edges
        .filter(|edge| span.0 < *edge && *edge < span.1)
        .chain([span.0, span.1])
        .collect();
    edges.sort_by(f64::total_cmp);
    edges.dedup();
    edges.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

/// Of what a piece stood over, the parts that are still together; the most of them, when something
/// else lies between now.
fn left_of<'a>(piece: usize, parts: &[Part<'a>]) -> Vec<Part<'a>> {
    let is_own = |part: &&Part| part.piece == Some(piece);
    let (own, others): (Vec<&Part>, Vec<&Part>) = parts.iter().partition(is_own);
    let mut runs: Vec<Vec<Part>> = Vec::new();
    for part in own {
        let is_apart = |run: &[Part]| {
            let between = (end_of(run), part.after.0);
            let mut others = others.iter();
            others.any(|other| between.0 <= other.after.0 && other.after.1 <= between.1)
        };
        match runs.last_mut() {
            Some(run) if !is_apart(run) => run.push(*part),
            _ => runs.push(vec![*part]),
        }
    }
    let length =
        |run: &Vec<Part>| -> f64 { run.iter().map(|part| part.after.1 - part.after.0).sum() };
    let longest = runs
        .into_iter()
        .max_by(|one, other| length(one).total_cmp(&length(other)));
    longest.unwrap_or_default()
}

/// Where the last of the parts ends now.
fn end_of(parts: &[Part]) -> Frame {
    parts.iter().map(|part| part.after.1).fold(0.0, f64::max)
}

/// What the pieces of a track, in the order of time, stood over before an edit.
struct Film<'a> {
    spans: Vec<Span>,
    shots: Vec<Shot<'a>>,
    /// By where they are now.
    parts: Vec<Part<'a>>,
    /// The parts each piece stays over.
    left: Vec<Vec<Part<'a>>>,
    end_before: Frame,
    end_after: Frame,
}

impl<'a> Film<'a> {
    /// Where each piece goes, or None for one that has nothing left. `others` are the places on the
    /// track that are taken.
    fn places(&self, others: &[Span]) -> Vec<Option<Span>> {
        let mut places: Vec<_> = (0..self.spans.len())
            .map(|piece| self.place(piece))
            .collect();
        if places.iter().all(Option::is_none) {
            return places;
        }
        let mut order: Vec<_> = (0..places.len()).collect();
        order.retain(|piece| places[*piece].is_some());
        order.sort_by(|one, other| {
            let start = |piece: &usize| places[*piece].map_or(0.0, |place| place.0);
            start(one).total_cmp(&start(other))
        });
        for pair in order.windows(2) {
            let next = places[pair[1]].map_or(0.0, |place| place.0);
            if let Some(place) = &mut places[pair[0]] {
                let was_joined = pair[0] < pair[1] && self.is_joined(pair[0], pair[1]);
                place.1 = if was_joined { next } else { place.1.min(next) };
            }
        }
        if self.is_covered()
            && let (Some(first), Some(last)) = (order.first(), order.last())
        {
            places[*first] = places[*first].map(|place| (0.0, place.1));
            places[*last] = places[*last].map(|place| (place.0, self.end_after));
        }
        let fitted = places.into_iter().zip(&self.spans);
        fitted
            .map(|(place, old)| place.map(|place| beside(place, others, *old)))
            .collect()
    }

    /// Whether the pieces between two were joined to each other and to these.
    fn is_joined(&self, from: usize, to: usize) -> bool {
        let mut pairs = self.spans[from..=to].windows(2);
        pairs.all(|pair| pair[0].1 == pair[1].0)
    }

    /// Whether the pieces together stood over the whole film.
    fn is_covered(&self) -> bool {
        let last = self.spans.len() - 1;
        self.spans[0].0 <= 0.0 && self.spans[last].1 >= self.end_before && self.is_joined(0, last)
    }

    /// Around what is left of a piece, with as much of the empty film beside it as it had. A piece of
    /// which nothing is left keeps what is empty where it was, or what took its place.
    fn place(&self, piece: usize) -> Option<Span> {
        let span = self.spans[piece];
        let is_under = |shot: &Shot| shot.start < span.1 && shot.end() > span.0;
        if !self.shots.iter().any(is_under) {
            return Some(span);
        }
        let left = &self.left[piece];
        let Some(first) = left.first() else {
            let earlier = self.parts.iter().filter(|part| part.before.1 <= span.0);
            let later = self.parts.iter().filter(|part| part.before.0 >= span.1);
            let last = earlier.max_by(|one, other| one.after.1.total_cmp(&other.after.1));
            let from = last.map_or(span.0, |last| last.after.1 + span.0 - last.before.1);
            let to = later
                .map(|part| part.after.0)
                .fold(self.end_after, f64::min);
            let to = to.min(from + span.1 - span.0);
            return (from < to).then_some((from, to));
        };
        let end = end_of(left);
        let last_before = left.iter().map(|part| part.before.1).fold(span.0, f64::max);
        let first_before = left.iter().map(|part| part.before.0).fold(span.1, f64::min);
        let others = self.parts.iter().filter(|part| part.piece != Some(piece));
        let earlier = others.clone().filter(|part| part.after.0 < first.after.0);
        let later = others.filter(|part| part.after.0 >= first.after.0);
        let before = earlier.map(|part| part.after.1).fold(0.0, f64::max);
        let beyond = self.end_after.max(end) + (span.1 - self.end_before).max(0.0);
        let next = later.map(|part| part.after.0).fold(beyond, f64::min);
        let lead = (first.after.0 - before).clamp(0.0, first_before - span.0);
        let tail = (next - end).max(0.0).min(span.1 - last_before);
        Some((first.after.0 - lead, end + tail))
    }

    /// Where a frame under a piece is now. What is gone counts as the frame where the film goes on.
    fn frame_now(&self, piece: usize, frame: Frame) -> Frame {
        let left = &self.left[piece];
        let under = |part: &&Part| (part.before.0..=part.before.1).contains(&frame);
        for part in left.iter().filter(under) {
            let now = part.old.frame_in(&part.now, frame);
            if (part.after.0..=part.after.1).contains(&now) {
                return now;
            }
        }
        let is_shot = |shot: &&Shot| (shot.start..shot.end()).contains(&frame);
        let is_gone = self.shots.iter().any(|shot| is_shot(&shot));
        let later = left.iter().filter(|part| part.before.0 >= frame);
        let next = later.min_by(|one, other| one.before.0.total_cmp(&other.before.0));
        match (next, left.last()) {
            (Some(next), _) if is_gone => next.after.0,
            (Some(next), _) => next.after.0 - (next.before.0 - frame),
            (None, Some(last)) if is_gone => last.after.1,
            (None, Some(last)) => last.after.1 + frame - last.before.1,
            (None, None) => frame,
        }
    }

    /// A piece at its new place, whose keys stay with the words.
    fn moved(&self, piece: usize, item: &Item, (from, to): Span) -> Item {
        let start = self.spans[piece].0;
        let is_rigid = self.left[piece].is_empty();
        let mut keys: Vec<Keyframe> = Vec::new();
        for key in item.keys.iter().flatten() {
            let now = match is_rigid {
                true => key.frame.min(to - from),
                false => self.frame_now(piece, start + key.frame).clamp(from, to) - from,
            };
            let key = Keyframe {
                frame: now,
                ..key.clone()
            };
            match keys.last_mut() {
                Some(last) if last.frame == now => *last = with_values_of(last, &key),
                _ => keys.push(key),
            }
        }
        Item {
            start: Some(from),
            duration: to - from,
            keys: item.keys.as_ref().map(|_| keys),
            ..item.clone()
        }
    }
}

/// Two keys that came to lie on one frame.
fn with_values_of(earlier: &Keyframe, later: &Keyframe) -> Keyframe {
    Keyframe {
        x: later.x.or(earlier.x),
        y: later.y.or(earlier.y),
        scale: later.scale.or(earlier.scale),
        opacity: later.opacity.or(earlier.opacity),
        ..later.clone()
    }
}

/// The part of a place that the other items of the track leave free. The old place when there is
/// none.
fn beside(place: Span, others: &[Span], old: Span) -> Span {
    let mut free = place;
    for (from, to) in others
        .iter()
        .filter(|other| other.0 < place.1 && other.1 > place.0)
    {
        if *from > free.0 {
            free.1 = free.1.min(*from);
        } else {
            free.0 = free.0.max(*to);
        }
    }
    if free.0 < free.1 { free } else { old }
}

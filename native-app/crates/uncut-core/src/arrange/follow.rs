//! Linked items follow by the difference: what an edit does to one of them, the others get too.
//! Nothing is worked out from the other item, so an edge that was trimmed alone stays where it is.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number;
use uncut_model::timeline::Starts;
use uncut_model::{
    DeleteItem, Edge, Frame, Id, Item, ItemType, Object, Op, Project, SlipItem, SplitItem, TrimItem,
};

use super::gaps::{clear_transition, gap_ops, shift_main_items, update_item};
use super::make_room::{changes_speed, make_room};
use super::paced::{Leader, is_paced};
use super::retime::{Retiming, retime_set};
use super::round::starts;
use super::round::{Round, Taken, in_frame, is_ramped, shows_by_in_point, speed_of};
use super::spans::{PieceLink, Segment, Span, segments_of, spans_of};
use super::{check_timeline, try_ops};
use crate::edit::{EditError, apply_unchecked};
use crate::links::{Links, Placed};
use crate::plan::fields::move_to;
use crate::source::{Stock, known_length, media_of, whole_frames_in};
use crate::words::{item_label, seconds};

/// A main item that moves can move other linked ones, whose mates follow in the next round.
const ROUNDS: usize = 4;
const SLACK: Frame = 1e-6;

/// The ops, and then those that make every linked item follow: moved, trimmed where the edges lined
/// up, split, cut, slipped, sped up and deleted with its mate. What is in their way then goes to
/// another track. An op marked `solo`, one that changes a link, what goes with a deleted track, and
/// a locked mate stay out of it.
/// Refused when a mate can't follow.
pub fn with_links(project: &Arc<Project>, ops: &[Op]) -> Result<Vec<Op>, String> {
    let linked = follow_links(project, ops)?;
    if linked.ops.len() == ops.len() {
        return Ok(linked.ops);
    }
    match linked.check(project) {
        Ok(_) => Ok(linked.ops),
        Err(_) if try_ops(project, ops).is_err() => Ok(ops.to_vec()),
        Err(why) => Err(refusal(&why)),
    }
}

/// The project after `with_links`, held to the rules of the timeline. The inner error is about the
/// ops as they are, the outer one about a linked item.
pub(crate) fn try_with_links(
    project: &Arc<Project>,
    ops: &[Op],
) -> Result<Result<Arc<Project>, String>, String> {
    let linked = follow_links(project, ops)?;
    let after = linked.check(project);
    let is_own = linked.ops.len() == ops.len();
    match after {
        Err(why) if !is_own => match try_ops(project, ops) {
            Ok(_) => Err(refusal(&why)),
            Err(own) => Ok(Err(own)),
        },
        after => Ok(after),
    }
}

/// Ops with those that follow from them.
struct Linked {
    ops: Vec<Op>,
    /// The project after them, when finding them out took applying them.
    after: Option<Arc<Project>>,
}

impl Linked {
    fn check(&self, project: &Arc<Project>) -> Result<Arc<Project>, String> {
        match &self.after {
            Some(after) => check_timeline(Arc::clone(after)),
            None => try_ops(project, &self.ops),
        }
    }
}

fn follow_links(project: &Arc<Project>, ops: &[Op]) -> Result<Linked, String> {
    let links = Links::new(&project.tracks);
    let changes_speed = changes_speed(ops);
    let left_alone = split_alone(project, &links, ops);
    if ops.is_empty() || (links.is_empty() && !changes_speed && left_alone.is_empty()) {
        return Ok(Linked {
            ops: ops.to_vec(),
            after: None,
        });
    }
    let mut follow = Follow {
        project,
        links: &links,
        ops,
        solo: solo_items(ops)
            .chain(gone_with_tracks(project, ops))
            .collect(),
        taken: Taken::new(project),
        all: ops.to_vec(),
    };
    let mut done = follow.run();
    if (changes_speed || follow.all.len() > ops.len())
        && let Ok(after) = done
    {
        done = follow.make_room(after);
    }
    if !left_alone.is_empty()
        && let Ok(after) = done
    {
        done = follow.unlink(&left_alone, after);
    }
    let ops_after = follow.all;
    match done {
        Ok(after) => Ok(Linked {
            ops: ops_after,
            after,
        }),
        Err(_) if ops_after.len() == ops.len() => Ok(Linked {
            ops: ops_after,
            after: None,
        }),
        Err(error) => {
            let why = &error.message;
            Err(refusal(why.strip_suffix('.').unwrap_or(why)))
        }
    }
}

/// The parts split off items that carry a link that nothing else has. It would link the parts to
/// each other.
fn split_alone<'a>(project: &Project, links: &Links, ops: &'a [Op]) -> Vec<&'a str> {
    let items = project.tracks.iter().flat_map(|track| &track.items);
    let alone = items.filter(|item| item.link.is_some() && links.member_id(&item.id).is_none());
    let mut alone: HashSet<&str> = alone.map(|item| item.id.as_str()).collect();
    let mut parts = Vec::new();
    for op in ops {
        if let Op::SplitItem(op) = op
            && alone.contains(op.item.as_str())
        {
            alone.insert(&op.new_id);
            parts.push(op.new_id.as_str());
        }
    }
    let relinked: HashSet<_> = solo_items(ops).collect();
    parts.retain(|part| !relinked.contains(part));
    parts
}

/// Why a linked item keeps an edit from being made.
pub(crate) fn refusal(why: &str) -> String {
    format!(
        "A linked item can't go along with that ({why}). Edit one side alone (hold ⌥ on the timeline) or unlink them first."
    )
}

/// The items that an edit sets apart from their mates.
pub(crate) fn solo_items(ops: &[Op]) -> impl Iterator<Item = &str> {
    ops.iter().filter_map(|op| {
        let (item, solo) = match op {
            Op::MoveItem(op) => (&op.item, op.solo),
            Op::TrimItem(op) => (&op.item, op.solo),
            Op::SplitItem(op) => (&op.item, op.solo),
            Op::SlipItem(op) => (&op.item, op.solo),
            Op::UpdateItem(op) => {
                let relinks = op.set.contains_key("link") || op.set.contains_key("linkedTo");
                (&op.item, Some(relinks || op.solo == Some(true)))
            }
            _ => return None,
        };
        (solo == Some(true)).then_some(item.as_str())
    })
}

/// The items that are on a track when it's deleted: those that no op moves off it or deletes.
fn gone_with_tracks<'a>(project: &'a Project, ops: &'a [Op]) -> impl Iterator<Item = &'a str> {
    let gone = ops.iter().filter_map(|op| match op {
        Op::DeleteTrack(op) => project.tracks.iter().find(|track| track.id == op.track),
        _ => None,
    });
    let items = gone.flat_map(|track| &track.items);
    let items = items.map(|item| item.id.as_str());
    items.filter(|id| !ops.iter().any(|op| named_item(op) == Some(id)))
}

struct Follow<'a> {
    project: &'a Arc<Project>,
    links: &'a Links<'a>,
    /// As sent.
    ops: &'a [Op],
    solo: HashSet<&'a str>,
    taken: Taken,
    /// `ops`, and what follows from them so far.
    all: Vec<Op>,
}

type Members<'a> = &'a [Placed<'a>];

impl<'a> Follow<'a> {
    /// Answers with the project after all ops, when it's at hand.
    fn run(&mut self) -> Result<Option<Arc<Project>>, EditError> {
        let starts = starts(self.project);
        let mut waiting: Vec<_> = self.links.groups().collect();
        for _ in 0..ROUNDS {
            let after = self.apply_all()?;
            let before = self.all.len();
            let mut queue = std::mem::take(&mut waiting).into_iter();
            let mut now = Arc::clone(&after);
            while self.follow_until_main(&starts, &now, &mut queue, &mut waiting)? {
                now = self.apply_all()?;
            }
            if self.all.len() == before {
                return Ok(Some(after));
            }
        }
        Ok(None)
    }

    fn make_room(
        &mut self,
        after: Option<Arc<Project>>,
    ) -> Result<Option<Arc<Project>>, EditError> {
        let after = match after {
            Some(after) => after,
            None => self.apply_all()?,
        };
        let followed = &self.all[self.ops.len()..];
        let moved = make_room(Arc::clone(&after), self.ops, followed, &mut self.taken)?;
        let is_done = moved.is_empty();
        self.all.extend(moved);
        Ok(is_done.then_some(after))
    }

    /// Takes the items that are still there out of their links.
    fn unlink(
        &mut self,
        parts: &[&str],
        after: Option<Arc<Project>>,
    ) -> Result<Option<Arc<Project>>, EditError> {
        let after = match after {
            Some(after) => after,
            None => self.apply_all()?,
        };
        let items = after.tracks.iter().flat_map(|track| &track.items);
        let linked = items.filter(|item| parts.contains(&item.id.as_str()));
        let unlinked = linked.filter_map(|item| PieceLink::Cleared.op_for(&item.id, item));
        self.all.extend(unlinked);
        Ok(None)
    }

    fn apply_all(&mut self) -> Result<Arc<Project>, EditError> {
        let after = apply_unchecked(self.project, &self.all)?;
        self.taken.see(&after);
        Ok(after)
    }

    /// Adds the ops for the links with a changed member, and puts the others in `unchanged`. True when
    /// it stopped after a mate on the main track: every later item may have moved with it.
    fn follow_until_main(
        &mut self,
        starts: &Starts,
        after: &Arc<Project>,
        queue: &mut impl Iterator<Item = Members<'a>>,
        unchanged: &mut Vec<Members<'a>>,
    ) -> Result<bool, EditError> {
        let round = Round::new(self.project, starts, after, &self.all, self.links)?;
        for members in queue {
            let Some(mates) = self.mates_to_move(&round, members) else {
                unchanged.push(members);
                continue;
            };
            let added = self.follow_link(&round, members, &mates)?;
            self.all.extend(added);
            if mates.iter().any(|mate| mate.track.is_main()) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn free<'b>(&self, members: &'b [Placed<'b>]) -> impl Iterator<Item = &'b Placed<'b>> {
        let is_free = |placed: &&Placed| !self.solo.contains(placed.item.id.as_str());
        members.iter().filter(is_free)
    }

    /// The members of a link that didn't change while another one did.
    fn mates_to_move<'b>(
        &self,
        round: &Round,
        members: &'b [Placed<'b>],
    ) -> Option<Vec<&'b Placed<'b>>> {
        let is_waiting = |placed: &&Placed| round.is_unchanged(placed) && !placed.is_locked();
        let mates: Vec<_> = self.free(members).filter(is_waiting).collect();
        let is_changed = self.free(members).any(|placed| !round.is_unchanged(placed));
        (is_changed && !mates.is_empty()).then_some(mates)
    }

    fn follow_link(
        &mut self,
        round: &Round,
        members: &[Placed],
        mates: &[&Placed],
    ) -> Result<Vec<Op>, EditError> {
        let changed = self
            .free(members)
            .filter(|placed| !round.is_unchanged(placed));
        let changed: Vec<_> = changed.collect();
        let driver = driver_of(&changed, self.ops);
        let change = Change::of(round, driver, &mut self.taken);
        let mut ops = Vec::new();
        for mate in mates {
            ops.extend(change.follow(mate, &mut self.taken)?);
        }
        ops.extend(change.piece_links());
        Ok(ops)
    }
}

/// The changed member that the others follow: one the ops name, else a clip, else the first.
fn driver_of<'a>(changed: &[&Placed<'a>], ops: &[Op]) -> &'a Item {
    let named: HashSet<_> = ops.iter().filter_map(named_item).collect();
    let by_name = changed
        .iter()
        .find(|placed| named.contains(placed.item.id.as_str()));
    let clip = || {
        changed
            .iter()
            .find(|placed| placed.item.item_type == ItemType::Clip)
    };
    by_name.or_else(clip).unwrap_or(&changed[0]).item
}

/// The item that an op changes. None for one it brings.
pub(crate) fn named_item(op: &Op) -> Option<&str> {
    let item = match op {
        Op::UpdateItem(op) => &op.item,
        Op::TrimItem(op) => &op.item,
        Op::SlipItem(op) => &op.item,
        Op::RollEdit(op) => &op.item,
        Op::SplitItem(op) => &op.item,
        Op::MoveItem(op) => &op.item,
        Op::DeleteItem(op) => &op.item,
        Op::SetTransition(op) => &op.item,
        Op::NestItems(op) => &op.item,
        Op::UnnestItem(op) => &op.item,
        _ => return None,
    };
    Some(item)
}

/// What an edit did to the item that its mates follow.
struct Change<'a> {
    round: &'a Round<'a>,
    driver: &'a Item,
    kind: ChangeKind<'a>,
}

enum ChangeKind<'a> {
    Deleted,
    Paced(&'a Item),
    Sped(&'a Item),
    Slipped(&'a Item),
    /// Moved, trimmed or cut.
    Cut(Vec<Span>),
}

impl<'a> Change<'a> {
    fn of(round: &'a Round<'a>, driver: &'a Item, taken: &mut Taken) -> Self {
        let kind = match round.pieces_of(driver) {
            [] => ChangeKind::Deleted,
            [now] if is_paced(driver, now) => ChangeKind::Paced(now),
            [now] if round.is_speed_changed(driver, now) => ChangeKind::Sped(now),
            [now] if round.is_slipped(driver, now) => ChangeKind::Slipped(now),
            _ => ChangeKind::Cut(spans_of(round, driver, taken)),
        };
        Self {
            round,
            driver,
            kind,
        }
    }

    fn follow(&self, mate: &Placed, taken: &mut Taken) -> Result<Vec<Op>, EditError> {
        match &self.kind {
            ChangeKind::Deleted => self.delete(mate),
            ChangeKind::Paced(now) => self.change_pace(now, mate),
            ChangeKind::Sped(now) => self.change_speed(now, mate),
            ChangeKind::Slipped(now) => Ok(self.slip(now, mate)),
            ChangeKind::Cut(spans) if spans.len() == 1 && spans[0].is_foreign => Ok(Vec::new()),
            ChangeKind::Cut(spans) => self.cut(spans, mate, taken),
        }
    }

    /// A piece that was split off gets a link of its own, with what its mates have over it.
    fn piece_links(&self) -> Vec<Op> {
        let ChangeKind::Cut(spans) = &self.kind else {
            return Vec::new();
        };
        let links = spans.iter();
        let links = links.filter_map(|span| span.link.op_for(&span.piece.id, &span.piece));
        links.collect()
    }

    fn delete(&self, mate: &Placed) -> Result<Vec<Op>, EditError> {
        let mut ops = vec![DeleteItem::new(mate.item.id.clone()).into()];
        if mate.track.is_main() {
            ops.extend(self.place_on_main(&ops, &HashMap::new())?);
        }
        Ok(ops)
    }

    /// The mate plays the way the driver does now: backwards, on its ramp, in a loop or held.
    fn change_pace(&self, now: &Item, mate: &Placed) -> Result<Vec<Op>, EditError> {
        let project = self.round.before;
        let Some(media) = media_of(project, mate.item) else {
            return Ok(Vec::new());
        };
        let leader = Leader {
            before: self.driver,
            now,
            length: media_of(project, self.driver).and_then(known_length),
            start: self.round.start_after(&now.id).unwrap_or(0.0),
            fps: project.canvas.fps,
        };
        let offset = self.round.start_before(mate.item) - self.round.start_before(self.driver);
        let Some(paced) = leader.followed_by(mate.item, media, offset) else {
            return Ok(Vec::new());
        };
        let mut set = paced.set;
        let id = &mate.item.id;
        if !mate.track.is_main() {
            set.insert("start".to_owned(), json::number(paced.start));
            return Ok(vec![update_item(id, set)]);
        }
        let mut ops = vec![update_item(id, set)];
        let wanted = HashMap::from([(id.clone(), paced.start)]);
        ops.extend(self.place_on_main(&ops, &wanted)?);
        Ok(ops)
    }

    fn slip(&self, now: &Item, mate: &Placed) -> Vec<Op> {
        let by = in_frame(now) - in_frame(self.driver);
        if is_ramped(mate.item) {
            return self.slip_on_ramp(mate, by);
        }
        if !shows_by_in_point(self.round.before, mate.item) {
            return Vec::new();
        }
        let frames = number::round(by / speed_of(self.driver));
        if frames == 0.0 {
            return Vec::new();
        }
        let mut ops = Vec::new();
        if !mate.track.is_main() {
            ops.extend(self.shorten_to_slip(mate.item, frames));
        }
        ops.push(SlipItem::new(mate.item.id.clone(), frames).into());
        ops
    }

    fn slip_on_ramp(&self, mate: &Placed, by: Frame) -> Vec<Op> {
        let item = mate.item;
        let slipped = in_frame(item) + by;
        let too_early = item.local_frame(f64::max(0.0, -slipped)).ceil();
        let length = media_of(self.round.before, item).and_then(known_length);
        let too_late = length.map_or(0.0, |length| {
            item.duration - (item.local_frame(length - slipped) + SLACK).floor()
        });
        let cut = |edge, frames: Frame| {
            let is_short = frames > 0.0 && frames < item.duration && !mate.track.is_main();
            is_short.then(|| TrimItem::new(item.id.clone(), edge, frames).into())
        };
        let from = f64::max(0.0, slipped + item.source_frames(too_early).round());
        let set = Object::from_iter([("in".to_owned(), json::number(from))]);
        let cuts = [cut(Edge::Start, too_early), cut(Edge::End, too_late)];
        let slip = update_item(&item.id, set);
        cuts.into_iter().flatten().chain([slip]).collect()
    }

    /// A sound that is longer than its picture can have less room to slip. It loses what its media
    /// doesn't have.
    fn shorten_to_slip(&self, item: &Item, frames: Frame) -> Option<Op> {
        let (from, speed) = (in_frame(item), speed_of(item));
        let slipped = from + number::round(frames * speed);
        let (edge, missing) = if slipped < 0.0 {
            (Edge::Start, (-slipped / speed).ceil())
        } else {
            let most = Stock::of(self.round.before, item).most(slipped, speed);
            (Edge::End, item.duration - most)
        };
        let is_short = missing > 0.0 && missing < item.duration;
        is_short.then(|| TrimItem::new(item.id.clone(), edge, missing).into())
    }

    /// The mate's speed changes by the same factor, about the start of the driver. Edges in line
    /// with the driver's stay so, as far as the mate's media reaches.
    fn change_speed(&self, now: &Item, mate: &Placed) -> Result<Vec<Op>, EditError> {
        let part = self.sped_part(now, mate);
        let item = mate.item;
        let speed = if part.speed == 1.0 {
            Value::Null
        } else {
            json::number(part.speed)
        };
        let keep_pitch = if now.keep_pitch == Some(false) {
            Value::Bool(false)
        } else {
            Value::Null
        };
        let mut fields = Object::new();
        fields.insert("speed".to_owned(), speed);
        fields.insert("keepPitch".to_owned(), keep_pitch);
        if part.from != in_frame(item) || part.cut > 0.0 {
            fields.insert("in".to_owned(), json::number(part.from));
        }
        if !mate.track.is_main() {
            fields.insert("start".to_owned(), json::number(part.start));
        }
        let mut ops = Vec::new();
        if part.cut > 0.0 {
            ops.push(TrimItem::new(item.id.clone(), Edge::Start, part.cut).into());
        }
        let trimmed = apply_unchecked(self.round.after, &ops)?;
        let mut items = trimmed.tracks.iter().flat_map(|track| &track.items);
        let left = items.find(|other| other.id == item.id);
        let to = Retiming {
            duration: part.duration,
            ratio: speed_of(self.driver) / speed_of(now),
            fps: self.round.before.canvas.fps,
        };
        let set = retime_set(left.map_or(item, |left| left), fields, to);
        ops.push(update_item(&item.id, set));
        if mate.track.is_main() {
            let wanted = HashMap::from([(item.id.clone(), part.start)]);
            ops.extend(self.place_on_main(&ops, &wanted)?);
        }
        Ok(ops)
    }

    fn sped_part(&self, now: &Item, mate: &Placed) -> Sped {
        let item = mate.item;
        let (old, new) = (speed_of(self.driver), speed_of(now));
        let stock = Stock::of(self.round.before, item);
        let speed = number::round(speed_of(item) * new / old * 1000.0) / 1000.0;
        let speed = stock.fastest(speed);
        // What the same edit cut off the driver's start, in frames of its media.
        let cut = in_frame(now) - in_frame(self.driver);
        let offset = self.round.start_before(item) - self.round.start_before(self.driver);
        let is_start_shared = offset == 0.0;
        let is_end_shared = offset + item.duration == self.driver.duration;

        let (from, lead, cut_off) = if is_start_shared {
            let from = f64::max(
                0.0,
                in_frame(item) + number::round(cut * speed_of(item) / old),
            );
            let cut_off = number::round(cut / old).clamp(0.0, item.duration - 1.0);
            (from, 0.0, cut_off)
        } else {
            let latest = if offset < self.driver.duration {
                now.duration - 1.0
            } else {
                f64::INFINITY
            };
            let lead = (offset * old - cut) / new;
            let (from, lead) = apart_from(in_frame(item), lead, speed, latest);
            (from, lead, 0.0)
        };
        let length = if is_end_shared {
            now.duration - lead
        } else {
            number::round(item.duration * old / new)
        };
        let start = self.round.start_after(&now.id).unwrap_or(0.0) + lead;
        let early = f64::max(0.0, -start);
        let from = from + number::round(early * speed);
        let (from, duration) = stock.fit(from, speed, f64::max(1.0, length - early));
        Sped {
            start: start + early,
            from,
            speed,
            duration,
            cut: cut_off,
        }
    }

    fn cut(&self, spans: &[Span], mate: &Placed, taken: &mut Taken) -> Result<Vec<Op>, EditError> {
        let item = mate.item;
        let start = self.round.start_before(item);
        let end = start + item.duration;
        let (from, to) = self.stretch_of(spans, item);
        if to - from < 1.0 {
            return self.delete(mate);
        }
        let trim = |edge, frames| Op::from(TrimItem::new(item.id.clone(), edge, frames));
        let mut ops = Vec::new();
        if from != start {
            ops.push(trim(Edge::Start, from - start));
        }
        if to != end {
            ops.push(trim(Edge::End, end - to));
        }
        let segments = segments_of(spans, from, to);
        let base = without_number(&item.id);
        let mut ids = vec![item.id.clone()];
        ids.extend(segments[1..].iter().map(|_| taken.new_item(base)));
        ops.extend(splits_at(&segments, &ids, item));
        let mut wanted = HashMap::new();
        for (segment, id) in segments.iter().zip(ids) {
            let Some(span) = segment.span else {
                ops.push(DeleteItem::new(id).into());
                continue;
            };
            let start = segment.from + span.shift;
            if !mate.track.is_main() && span.shift != 0.0 {
                ops.push(move_to(&id, None, start));
            }
            ops.extend(span.link.op_for(&id, item));
            wanted.insert(id, start);
        }
        if !mate.track.is_main() {
            return Ok(ops);
        }
        match segments[..] {
            [ref only] if ops.is_empty() => {
                Ok(self.shift_on_main(item, only.span.map_or(0.0, |span| span.shift)))
            }
            _ => {
                ops.extend(self.place_on_main(&ops, &wanted)?);
                Ok(ops)
            }
        }
    }

    /// What the mate covers before its parts move. An edge in line with the driver's goes with it,
    /// as far as the mate's media reaches. One over a part that was cut off the driver goes to the
    /// cut, and one beside the driver stays.
    fn stretch_of(&self, spans: &[Span], item: &Item) -> (Frame, Frame) {
        let start = self.round.start_before(item);
        let end = start + item.duration;
        let driver_start = self.round.start_before(self.driver);
        let driver_end = driver_start + self.driver.duration;
        let (before, after) = room_of(self.round.before, item);
        let (first, last) = (spans[0].from, spans[spans.len() - 1].to);
        let from = match start.total_cmp(&driver_start) {
            Ordering::Less => start,
            Ordering::Equal => first,
            Ordering::Greater => f64::max(start, first),
        };
        let to = match end.total_cmp(&driver_end) {
            Ordering::Less => f64::min(end, last),
            Ordering::Equal => last,
            Ordering::Greater => end,
        };
        (f64::max(from, start - before), f64::min(to, end + after))
    }

    fn shift_on_main(&self, item: &Item, shift: Frame) -> Vec<Op> {
        match self.round.after.main_track() {
            Some(main) if shift != 0.0 => {
                shift_main_items(main, &HashSet::from([item.id.clone()]), shift).ops
            }
            _ => Vec::new(),
        }
    }

    /// The gaps that put the parts of a main mate where they should be after `ops`, and every other
    /// main item where the edit put it. A transition over a new gap or a changed cut goes.
    fn place_on_main(&self, ops: &[Op], wanted: &HashMap<Id, Frame>) -> Result<Vec<Op>, EditError> {
        let after = apply_unchecked(self.round.after, ops)?;
        let Some(main) = after.main_track() else {
            return Ok(Vec::new());
        };
        let now = starts(&after);
        let start_of = |item: &Item| {
            let wanted = wanted.get(&item.id).copied();
            let start = wanted.or_else(|| self.round.start_after(&item.id));
            start.unwrap_or_else(|| now[item.id.as_str()])
        };
        let gaps = gap_ops(&main.items, start_of, &HashSet::new());
        let mut placed = Vec::new();
        let mut before: Option<&Arc<Item>> = None;
        for item in &main.items {
            let end = before.map_or(0.0, |before| gaps.starts[&before.id] + before.duration);
            let is_cut = wanted.contains_key(&item.id)
                || before.is_some_and(|before| wanted.contains_key(&before.id));
            if item.transition_in.is_some() && (gaps.starts[&item.id] > end || is_cut) {
                placed.push(clear_transition(&item.id));
            }
            before = Some(item);
        }
        placed.extend(gaps.ops);
        Ok(placed)
    }
}

/// Cuts an item into these parts of it. Where in points are rounded the last part is cut off
/// first, so that each counts its own from the start of the whole.
fn splits_at(segments: &[Segment], ids: &[Id], item: &Item) -> Vec<Op> {
    let is_rounded = is_ramped(item) || speed_of(item) != 1.0;
    let split = |index: usize| {
        let whole = if is_rounded { 0 } else { index - 1 };
        let at = segments[index].from - segments[whole].from;
        SplitItem::new(ids[whole].clone(), at, ids[index].clone()).into()
    };
    let mut splits: Vec<_> = (1..segments.len()).map(split).collect();
    if is_rounded {
        splits.reverse();
    }
    splits
}

/// A linked item at its new speed.
struct Sped {
    start: Frame,
    from: Frame,
    speed: f64,
    duration: Frame,
    /// Frames that go off its start before it gets its speed.
    cut: Frame,
}

/// The in point and the whole frame of a sound that starts `lead` frames after its picture. What
/// the rounding moves it by, it plays later or earlier of its media.
fn apart_from(from: Frame, lead: Frame, speed: f64, latest: Frame) -> (Frame, Frame) {
    let at = |start: Frame| (from + number::round((start - lead) * speed), start);
    let near = at(number::round(lead).min(latest));
    if near.0 >= 0.0 {
        return near;
    }
    let (from, start) = at(lead.ceil().min(latest));
    (f64::max(0.0, from), start)
}

/// How far an item's edges may grow before its media ends. A still, a loop and a held clip go on.
fn room_of(project: &Project, item: &Item) -> (Frame, Frame) {
    if is_ramped(item) {
        return room_on_ramp(project, item);
    }
    if !shows_by_in_point(project, item) {
        return (f64::INFINITY, f64::INFINITY);
    }
    let (from, speed) = (in_frame(item), speed_of(item));
    let most = Stock::of(project, item).most(from, speed);
    (
        whole_frames_in(from, speed),
        f64::max(0.0, most - item.duration),
    )
}

fn room_on_ramp(project: &Project, item: &Item) -> (Frame, Frame) {
    let from = in_frame(item);
    let length = media_of(project, item).and_then(known_length);
    let after = length.map_or(f64::INFINITY, |length| {
        (item.local_frame(length - from) + SLACK).floor() - item.duration
    });
    let before = (SLACK - item.local_frame(-from)).floor();
    (before.max(0.0), after.max(0.0))
}

/// The name that the ids of an item's parts start with.
pub(crate) fn without_number(id: &str) -> &str {
    let base = match id.rsplit_once('-') {
        Some((base, number))
            if !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit()) =>
        {
            base
        }
        _ => id,
    };
    if base.is_empty() { "item" } else { base }
}

/// What the history says about the ops that `with_links` added to an edit.
pub fn link_lines(project: &Project, ops: &[Op], synced: &[Op]) -> Vec<String> {
    let added = synced.iter().skip(ops.len());
    added.filter_map(|op| link_line(project, op)).collect()
}

fn link_line(project: &Project, op: &Op) -> Option<String> {
    let label = |id: &str| item_label(project, id);
    let seconds = |frames| seconds(frames, project.canvas.fps);
    let line = match op {
        Op::DeleteItem(op) => {
            format!("Deleted {} with the item it's linked to", label(&op.item))
        }
        Op::SplitItem(op) => format!(
            "Split {} with the item it's linked to (new piece {})",
            label(&op.item),
            op.new_id
        ),
        Op::TrimItem(op) => format!(
            "Trimmed {} with the item it's linked to: {} edge by {}",
            label(&op.item),
            op.edge,
            seconds(op.frames)
        ),
        Op::MoveItem(op) if op.track.is_some() => {
            format!("Moved {} to another track to make room", label(&op.item))
        }
        Op::MoveItem(op) => format!(
            "Moved {} with the item it's linked to, to {}",
            label(&op.item),
            seconds(op.start?)
        ),
        Op::UpdateItem(op) if op.set.contains_key("speed") => {
            format!(
                "Changed {}'s speed with the item it's linked to",
                label(&op.item)
            )
        }
        _ => return None,
    };
    Some(line)
}

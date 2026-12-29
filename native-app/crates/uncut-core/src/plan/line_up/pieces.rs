//! A recording that was cut already: what the others heard is cut the same, so that the right
//! part of it plays with each piece.

use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};
use serde_json::Value;
use uncut_compat::number::round;
use uncut_model::{DeleteItem, Frame, Id, InsertItem, Item, ItemType, JsonField, Object, Op};

use super::{Recording, is_plain, media_of, near, speed_of};
use crate::arrange::{link_set, taken_ids, unique_id, update_item};
use crate::edit::part_of;
use crate::links::link_names;
use crate::plan::desk::{Desk, Spot, home_kind};
use crate::plan::fields::move_to;
use crate::plan::lanes::Lanes;
use crate::plan::{Plan, drop_transitions};
use crate::same_sound::SameSound;

/// Shorter stretches with or without a sound aren't worth a cut.
pub(super) const LEAST: Frame = 5.0;
/// What was put in whole frames may be off by this without being wrong.
const ROUNDED: Frame = 0.75;
/// The same between two that were.
const ROUNDED_TWICE: Frame = 1.01;

/// Pieces that play one after the other as they were recorded.
struct Stretch<'a>(Vec<Spot<'a>>);

impl Stretch<'_> {
    fn start(&self) -> Frame {
        self.0[0].start
    }

    fn end(&self) -> Frame {
        self.0[self.0.len() - 1].end()
    }

    fn length(&self) -> Frame {
        self.end() - self.start()
    }

    fn speed(&self) -> f64 {
        speed_of(self.0[0].item)
    }

    /// The second of the recording that plays at a frame of the timeline.
    fn second_at(&self, frame: Frame, fps: f64) -> f64 {
        second_at(&self.0[0], frame, fps)
    }

    fn goes_on_in(&self, next: &Spot) -> bool {
        let last = &self.0[self.0.len() - 1];
        let played = in_of(last.item) + last.item.source_frames(last.item.duration);
        last.end() == next.start
            && speed_of(last.item) == speed_of(next.item)
            && (played - in_of(next.item)).abs() < 1.0
    }
}

fn in_of(item: &Item) -> Frame {
    item.in_frame.unwrap_or(0.0)
}

pub(super) fn second_at(spot: &Spot, frame: Frame, fps: f64) -> f64 {
    (in_of(spot.item) + (frame - spot.start) * speed_of(spot.item)) / fps
}

/// A recording that stays where its clips are.
pub(super) struct Host<'a> {
    pub media: &'a str,
    pub name: String,
    pub lane: usize,
    pub picture: Picture<'a>,
}

/// All that the timeline shows of it.
pub(super) struct Picture<'a> {
    stretches: Vec<Stretch<'a>>,
    /// Those that play backwards or at a changing speed.
    pub skipped: Vec<Spot<'a>>,
}

impl<'a> Picture<'a> {
    pub fn count(&self) -> usize {
        self.pieces().count()
    }

    pub fn pieces(&self) -> impl Iterator<Item = &Spot<'a>> {
        self.stretches.iter().flat_map(|stretch| &stretch.0)
    }
}

/// How the frames of a stretch go with those of a recording where that is now.
#[derive(Clone, Copy)]
struct Fit {
    /// The frame of the timeline where the recording has what belongs at the start of the stretch.
    from: Frame,
    /// So many of its frames belong under one of the stretch.
    faster: f64,
}

impl Fit {
    fn there(&self, local: Frame) -> Frame {
        self.from + local * self.faster
    }

    fn back(&self, there: Frame) -> Frame {
        (there - self.from) / self.faster
    }
}

/// How the timeline has to be cut for one stretch.
struct Match<'r, 'a> {
    fit: Fit,
    recording: &'r Recording<'a>,
    stretch: &'r Stretch<'a>,
    pace: f64,
}

/// A part of an item where it belongs.
struct Part<'a> {
    of: Spot<'a>,
    item: Item,
}

#[derive(Default)]
pub(super) struct Laid {
    pub ops: Vec<Op>,
    /// The parts that are new.
    pub items: Vec<Id>,
    /// The media that something is there of.
    pub media: HashSet<Id>,
    /// Some of what was there isn't any more.
    pub is_shorter: bool,
    /// What was done about clocks that run differently.
    pub clocks: Vec<String>,
}

/// How a recording plays with a picture now.
pub(super) enum Known {
    Nowhere,
    Right(SameSound),
    /// It goes with some pieces only.
    OutOfLine,
}

impl Desk {
    /// None when nothing can go along with any of its pieces.
    pub(super) fn host<'a>(&'a self, lead: &Spot<'a>) -> Option<Host<'a>> {
        let is_piece = |spot: &Spot| {
            spot.item.media == lead.item.media && spot.item.item_type == ItemType::Clip
        };
        let mut pieces: Vec<_> = self.spots_on(lead.lane).filter(is_piece).collect();
        pieces.sort_by(|one, other| one.start.total_cmp(&other.start));
        let (plain, skipped): (Vec<_>, Vec<_>) =
            pieces.into_iter().partition(|spot| is_plain(spot.item));
        let mut stretches: Vec<Stretch> = Vec::new();
        for piece in plain {
            match stretches.last_mut().filter(|last| last.goes_on_in(&piece)) {
                Some(last) => last.0.push(piece),
                None => stretches.push(Stretch(vec![piece])),
            }
        }
        (!stretches.is_empty()).then(|| Host {
            media: media_of(lead),
            name: self.name(lead),
            lane: lead.lane,
            picture: Picture { stretches, skipped },
        })
    }

    pub(super) fn known(&self, picture: &Picture, good: &[&Recording]) -> Known {
        let fps = self.fps();
        let mut pairs = Vec::new();
        for stretch in &picture.stretches {
            for recording in good {
                let lead = &recording.lead;
                let from = lead.start.max(stretch.start());
                let to = lead.end().min(stretch.end());
                if to <= from {
                    continue;
                }
                let pace = stretch.speed() / speed_of(lead.item) - 1.0;
                if !near(1.0 + pace) || !is_plain(lead.item) {
                    return Known::OutOfLine;
                }
                let middle = f64::midpoint(from, to);
                let heard = second_at(lead, middle, fps);
                let shown = stretch.second_at(middle, fps);
                let offset = shown - heard * (1.0 + pace);
                pairs.push((to - from, heard, shown, SameSound { offset, pace }));
            }
        }
        let longest = pairs.iter().max_by(|one, other| one.0.total_cmp(&other.0));
        let Some((.., same)) = longest.copied() else {
            return Known::Nowhere;
        };
        let agree = |(_, heard, shown, _): &(Frame, f64, f64, SameSound)| {
            (same.at(*heard) - shown).abs() * fps <= ROUNDED_TWICE
        };
        match pairs.iter().all(agree) {
            true => Known::Right(same),
            false => Known::OutOfLine,
        }
    }

    /// Cuts recordings along the pieces of those that stay and puts each part where it belongs,
    /// linked to its piece. What no piece shows goes. `between`: how the times of a recording go
    /// with those of one that stays.
    pub(super) fn lay_along(
        &self,
        hosts: &[Host],
        guests: &[&Recording],
        between: &dyn Fn(&str, &str) -> Option<SameSound>,
    ) -> Result<Laid, String> {
        let mut links = Links::new(self);
        let mut parts = Vec::new();
        let mut clocks = IndexMap::new();
        for host in hosts {
            for stretch in &host.picture.stretches {
                let mut matches = Vec::new();
                for guest in guests {
                    if let Some(same) = between(host.media, guest.media()) {
                        let fit = self.fit_under(stretch, &guest.lead, same);
                        matches.push(Match {
                            fit,
                            recording: guest,
                            stretch,
                            pace: same.pace,
                        });
                    }
                }
                let is_off = |it: &Match| (it.fit.from - it.stretch.start()).abs();
                matches.sort_by(|one, other| is_off(one).total_cmp(&is_off(other)));
                let mut covered: HashMap<&str, Vec<(Frame, Frame)>> = HashMap::new();
                for found in &matches {
                    let media = found.recording.media();
                    let covered = covered.entry(media).or_default();
                    for span in found.free_spans(covered) {
                        covered.push(span);
                        parts.extend(self.parts_under(found, span, &mut links));
                        if found.is_paced() {
                            clocks
                                .entry(media)
                                .or_insert((found.recording.lead, found.pace));
                        }
                    }
                }
            }
        }
        let media: HashSet<Id> = parts
            .iter()
            .map(|part| media_of(&part.of).to_owned())
            .collect();
        let laid = guests.iter().filter(|guest| media.contains(guest.media()));
        let laid: Vec<_> = laid.flat_map(|guest| &guest.members).copied().collect();
        let played = |item: &Item| item.source_frames(item.duration);
        let before: Frame = laid.iter().map(|spot| played(spot.item)).sum();
        let after: Frame = parts.iter().map(|part| played(&part.item)).sum();
        let clocks = clocks.into_values();
        let clocks = clocks.map(|(lead, pace)| self.clock_note(&self.name(&lead), pace));
        let clocks = clocks.collect();
        let mut ops = links.ops;
        let items = self.lay_ops(&laid, parts, &mut ops)?;
        Ok(Laid {
            ops,
            items,
            media,
            is_shorter: before - after >= LEAST,
            clocks,
        })
    }

    fn fit_under(&self, stretch: &Stretch, lead: &Spot, same: SameSound) -> Fit {
        let fps = self.fps();
        let same = same.turned();
        let there = |frame: Frame| {
            let second = same.at(stretch.second_at(frame, fps));
            lead.start + (second * fps - in_of(lead.item)) / speed_of(lead.item)
        };
        let faster = stretch.speed() * (1.0 + same.pace) / speed_of(lead.item);
        if ((faster - 1.0) * stretch.length()).abs() >= 1.0 {
            return Fit {
                from: there(stretch.start()),
                faster,
            };
        }
        let middle = stretch.start() + stretch.length() / 2.0;
        let off = there(middle) - middle;
        let off = if off.abs() <= ROUNDED {
            0.0
        } else {
            round(off)
        };
        Fit {
            from: stretch.start() + off,
            faster: 1.0,
        }
    }

    /// The items of a recording between two frames of a stretch, cut at the pieces.
    fn parts_under<'a>(
        &self,
        found: &Match<'_, 'a>,
        span: (Frame, Frame),
        links: &mut Links,
    ) -> Vec<Part<'a>> {
        let mut parts = Vec::new();
        for spot in &found.recording.members {
            let Some(item) = self.part_under(found, spot, span) else {
                continue;
            };
            let start = item.start.unwrap_or(0.0);
            for piece in &found.stretch.0 {
                let from = piece.start.max(start);
                let to = piece.end().min(start + item.duration);
                let is_all = to - from == piece.item.duration;
                if to <= from || to - from < LEAST && !is_all {
                    continue;
                }
                if let Some(part) = part_of(self.project(), &item, from - start, to - start) {
                    let item = Item {
                        link: Some(links.of(piece)),
                        linked_to: None,
                        ..part
                    };
                    parts.push(Part { of: *spot, item });
                }
            }
        }
        parts
    }

    fn part_under(&self, found: &Match, spot: &Spot, (from, to): (Frame, Frame)) -> Option<Item> {
        let Match { fit, stretch, .. } = found;
        let first = round(fit.there(from)).max(spot.start);
        let last = round(fit.there(to)).min(spot.end());
        if last - first < 1.0 {
            return None;
        }
        let part = part_of(
            self.project(),
            spot.item,
            first - spot.start,
            last - spot.start,
        )?;
        let start = round(fit.back(first)).max(from);
        let end = round(fit.back(last)).min(to);
        let mut item = part;
        if fit.faster != 1.0 && self.has_time(spot.item) {
            let wanted = (end - start).max(1.0);
            let (set, _) = self.at_pace(&item, fit.faster, wanted, stretch.0[0].item);
            item = with_fields(&item, set)?;
        }
        item.start = Some(stretch.start() + start);
        Some(item)
    }

    /// The ops that leave these parts of the items that were there, and the ids of the new ones.
    fn lay_ops(
        &self,
        laid: &[Spot],
        parts: Vec<Part>,
        ops: &mut Vec<Op>,
    ) -> Result<Vec<Id>, String> {
        let mut taken = taken_ids(self.project());
        let mut lanes = Lanes::new(&self.project().tracks);
        let mut leaving = IndexSet::new();
        let mut placed = Vec::new();
        let mut parts_of: HashMap<Id, Vec<Item>> = HashMap::new();
        for part in parts {
            let parts = parts_of.entry(part.of.item.id.clone()).or_default();
            parts.push(part.item);
        }
        let mut gone = HashSet::new();
        for spot in laid {
            let mut parts = parts_of.remove(&spot.item.id).unwrap_or_default();
            let kept = parts.iter().position(|part| part == &**spot.item);
            if let Some(kept) = kept {
                parts.remove(kept);
            } else {
                self.editable(&spot.item.id)?;
                gone.insert(spot.item.id.as_str());
                if parts.first().is_none_or(|part| part.link != spot.item.link) {
                    leaving.insert(spot.item.id.as_str());
                }
            }
            placed.push((spot, kept.is_none(), parts));
        }
        lanes.take_out(&gone);
        ops.extend(self.unlink_left_alone(&leaving));
        let mut new = Vec::new();
        for (spot, mut is_first, parts) in placed {
            if parts.is_empty() && is_first {
                let link = self.is_linked(&spot.item.id);
                ops.extend(link.then(|| update_item(&spot.item.id, link_set(None, spot.item))));
                ops.push(DeleteItem::new(spot.item.id.clone()).into());
            }
            for part in parts {
                let place = (part.start.unwrap_or(0.0), part.duration);
                let track = lanes.room_beside(&spot.track.id, place, &mut taken, ops);
                if std::mem::take(&mut is_first) {
                    let set = fields_between(spot.item, &part);
                    let mut own = Vec::new();
                    if track != spot.track.id {
                        own.push(move_to(&part.id, Some(&track), place.0));
                    }
                    own.push(update_item(&part.id, set));
                    ops.extend(Plan::new(own, "").alone(&part.id).ops);
                    lanes.put(&track, None, part);
                    continue;
                }
                let part = Item {
                    id: unique_id(&spot.item.id, &mut taken),
                    ..part
                };
                new.push(part.id.clone());
                ops.push(InsertItem::new(track.clone(), object_of(&part)).into());
                lanes.put(&track, None, part);
            }
        }
        Ok(new)
    }

    /// The ops that take recordings off the main track, which hold what plays with the pieces.
    pub(super) fn off_main(&self, others: &[&Recording]) -> Vec<Op> {
        let members = others.iter().flat_map(|recording| &recording.members);
        let on_main: Vec<_> = members.filter(|spot| spot.is_main()).collect();
        let mut taken = taken_ids(self.project());
        let mut lanes = Lanes::new(&self.project().tracks);
        let lost = on_main
            .iter()
            .flat_map(|spot| [Some(spot.item), spot.next()]);
        let mut ops = drop_transitions(lost.flatten().map(|item| &**item));
        for spot in on_main {
            let (kind, duration) = (home_kind(spot.item.item_type), spot.item.duration);
            let free = lanes.free(kind, spot.start, duration);
            let track = free.map(|track| track.id.clone()).unwrap_or_else(|| {
                let (op, id) = lanes.add(kind, &mut taken);
                ops.push(op);
                id
            });
            let id = &spot.item.id;
            ops.extend(
                Plan::new(vec![move_to(id, Some(&track), spot.start)], "")
                    .alone(id)
                    .ops,
            );
            let moved = Item {
                start: Some(spot.start),
                ..Item::clone(spot.item)
            };
            lanes.put(&track, None, moved);
        }
        ops
    }

    /// Whether a recording heard what one of the pieces shows.
    pub(super) fn is_under(&self, picture: &Picture, it: &Recording, same: SameSound) -> bool {
        picture.stretches.iter().any(|stretch| {
            let fit = self.fit_under(stretch, &it.lead, same);
            let found = Match {
                fit,
                recording: it,
                stretch,
                pace: 0.0,
            };
            !found.free_spans(&[]).is_empty()
        })
    }
}

impl Match<'_, '_> {
    /// Whether the speed is changed because of the clock.
    fn is_paced(&self) -> bool {
        self.pace != 0.0 && self.fit.faster != 1.0
    }

    /// The frames of the stretch that this recording has and that nothing covers yet.
    fn free_spans(&self, covered: &[(Frame, Frame)]) -> Vec<(Frame, Frame)> {
        let (members, length) = (&self.recording.members, self.stretch.length());
        let start = members.iter().map(|spot| spot.start);
        let start = start.fold(f64::INFINITY, f64::min);
        let end = members.iter().map(Spot::end).fold(0.0, f64::max);
        let from = round(self.fit.back(start)).max(0.0);
        let to = round(self.fit.back(end)).min(length);
        let mut free = vec![(from, to)];
        for (begins, ends) in covered {
            let around =
                |(from, to): (Frame, Frame)| [(from, to.min(*begins)), (from.max(*ends), to)];
            free = free.into_iter().flat_map(around).collect();
        }
        free.retain(|(from, to)| {
            let is_all = to - from == length;
            to - from >= LEAST || is_all
        });
        free
    }
}

/// The names of the links between pieces and what is laid under them.
struct Links {
    taken: HashSet<String>,
    of_piece: HashMap<Id, String>,
    ops: Vec<Op>,
}

impl Links {
    fn new(desk: &Desk) -> Self {
        Self {
            taken: link_names(desk.project()),
            of_piece: HashMap::new(),
            ops: Vec::new(),
        }
    }

    fn of(&mut self, piece: &Spot) -> String {
        let own = piece.item.link.as_ref().filter(|link| !link.is_empty());
        if let Some(link) = own.or_else(|| self.of_piece.get(&piece.item.id)) {
            return link.clone();
        }
        let link = unique_id("link", &mut self.taken);
        let set = link_set(Some(&link), piece.item);
        self.ops.push(update_item(&piece.item.id, set));
        self.of_piece.insert(piece.item.id.clone(), link.clone());
        link
    }
}

fn object_of(item: &Item) -> Object {
    match item.to_value() {
        Value::Object(object) => object,
        _ => Object::new(),
    }
}

fn with_fields(item: &Item, set: Object) -> Option<Item> {
    let mut object = object_of(item);
    object.extend(set);
    object.retain(|_, value| !value.is_null());
    Item::from_value(Value::Object(object)).ok()
}

/// The fields that make one item like another.
fn fields_between(from: &Item, to: &Item) -> Object {
    let (from, mut set) = (object_of(from), object_of(to));
    for key in from.keys().filter(|key| !object_of(to).contains_key(*key)) {
        set.insert(key.clone(), Value::Null);
    }
    set.retain(|key, value| from.get(key) != Some(value));
    set
}

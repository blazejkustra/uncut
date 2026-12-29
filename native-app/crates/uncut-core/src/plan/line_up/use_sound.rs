//! Which of several recordings is heard: the best one, and another where that one has nothing.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use uncut_compat::number::round;
use uncut_model::{Frame, Id, Item, ItemType, Object, Op, SplitItem};

use super::pieces::{Host, Known, LEAST, Laid};
use super::report::and_list;
use super::{Recording, SameSounds, media_of};
use crate::arrange::{taken_ids, unique_id, update_item};
use crate::plan::desk::{Desk, Spot};
use crate::plan::detach::DetachTo;
use crate::plan::fields::Fields;
use crate::plan::{Plan, Planned, Tracked};
use crate::sound::sound_media;

/// One sound goes over into another in so many seconds, and in one frame at least.
const CROSSFADE: f64 = 0.02;

/// One of several recordings of the same thing that could be the one that is heard.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundToUse {
    pub item: Id,
    pub name: String,
    /// It is the only one that is heard, and linked to the picture.
    pub is_used: bool,
}

type Span = (Frame, Frame);

/// A stretch in which the good sound has nothing, though something else was recorded.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hole {
    from: Frame,
    to: Frame,
    /// The good sound ends where it begins, or begins where it ends.
    is_after: bool,
    is_before: bool,
}

impl Hole {
    /// Where the other sound is heard: a little under the good one at both sides.
    fn filled(&self, fade: Frame) -> Span {
        let before = if self.is_after { fade } else { 0.0 };
        let after = if self.is_before { fade } else { 0.0 };
        (self.from - before, self.to + after)
    }
}

fn joined_up(mut spans: Vec<Span>, least_gap: Frame) -> Vec<Span> {
    spans.sort_by(|one, other| one.0.total_cmp(&other.0));
    let mut joined: Vec<Span> = Vec::new();
    for (from, to) in spans {
        match joined.last_mut() {
            Some(last) if from - last.1 < least_gap => last.1 = last.1.max(to),
            _ => joined.push((from, to)),
        }
    }
    joined
}

fn holes(recorded: Vec<Span>, good: Vec<Span>, least: Frame) -> Vec<Hole> {
    let mut good = joined_up(good, least);
    good.retain(|(from, to)| to - from >= least);
    let mut holes = Vec::new();
    for (start, end) in joined_up(recorded, 1.0) {
        let mut from = start;
        for (begins, ends) in good.iter().filter(|it| it.0 < end && start < it.1) {
            holes.push(Hole {
                from,
                to: *begins,
                is_after: from > start,
                is_before: true,
            });
            from = from.max(*ends);
        }
        holes.push(Hole {
            from,
            to: end,
            is_after: from > start,
            is_before: false,
        });
    }
    holes.retain(|hole| hole.to - hole.from >= least);
    holes
}

/// Who is heard where.
struct Parts<'a> {
    good: Vec<Spot<'a>>,
    /// What is heard now of the recording with the picture. Empty when that is the good one.
    fallback: Vec<Spot<'a>>,
    /// What else is heard now.
    others: Vec<Spot<'a>>,
    holes: Vec<Hole>,
    fade: Frame,
}

impl Parts<'_> {
    /// Where an item has to be cut so that each part of it is either heard or not.
    fn cuts(&self, spot: &Spot) -> Vec<Frame> {
        let edges = self.holes.iter().flat_map(|hole| {
            let (from, to) = hole.filled(self.fade);
            [(hole.from, from), (hole.to, to)]
        });
        let is_within = |edge: Frame| spot.start < edge && edge < spot.end();
        let within = edges.filter(|(hole, filled)| is_within(*hole) && is_within(*filled));
        within.map(|(_, filled)| filled).collect()
    }

    /// Without the short fades of an earlier choice where the good sound goes on in the next piece.
    fn healed(&self, spot: &Spot) -> Object {
        let goes_on = |one: &Spot, next: &Spot| {
            let played =
                one.item.in_frame.unwrap_or(0.0) + one.item.source_frames(one.item.duration);
            one.end() == next.start && (played - next.item.in_frame.unwrap_or(0.0)).abs() < 1.0
        };
        let is_ours = |fade: Option<Frame>| fade == Some(self.fade);
        let from_before = self.good.iter().any(|it| goes_on(it, spot));
        let into_next = self.good.iter().any(|it| goes_on(spot, it));
        Fields::new()
            .when(from_before && is_ours(spot.item.fade_in), |it| {
                it.null("fadeIn")
            })
            .when(into_next && is_ours(spot.item.fade_out), |it| {
                it.null("fadeOut")
            })
            .into_object()
    }

    fn hole_of(&self, spot: &Spot) -> Option<&Hole> {
        self.holes.iter().find(|hole| {
            let (from, to) = hole.filled(self.fade);
            from <= spot.start && spot.end() <= to
        })
    }
}

/// Clips and what was lined up with them: the recordings that are linked to their pieces.
pub(super) struct Cast<'a> {
    pub hosts: Vec<Host<'a>>,
    /// The recordings of the clips themselves.
    pub owns: Vec<Recording<'a>>,
    pub parties: Vec<Recording<'a>>,
}

impl Cast<'_> {
    fn is_own(&self, media: &str) -> bool {
        self.hosts.iter().any(|host| host.media == media)
    }

    fn has(&self, media: &str) -> bool {
        self.is_own(media) || self.parties.iter().any(|it| it.media() == media)
    }
}

const NOT_IN_LINE: &str = "Line them up by sound first.";

impl Desk {
    /// Nothing but what is linked to a clip takes part: music that plays meanwhile isn't touched.
    pub(super) fn cast(&self, items: &[Id]) -> Cast<'_> {
        let recordings = self.all_recordings(items);
        let has_main = recordings.iter().any(Recording::is_on_main);
        let mut hosts: Vec<Host> = Vec::new();
        for it in recordings.iter().filter(|it| it.is_picture()) {
            let is_first = it.is_on_main() || !has_main && hosts.is_empty();
            let is_known = hosts.iter().any(|host| host.media == it.media());
            if is_first && !is_known && it.lead.item.item_type == ItemType::Clip {
                hosts.extend(self.host(&it.lead));
            }
        }
        let (owns, others): (Vec<_>, Vec<_>) = recordings
            .into_iter()
            .partition(|it| hosts.iter().any(|host| host.media == it.media()));
        let linked: HashSet<&str> = owns.iter().flat_map(|it| &it.linked_to).copied().collect();
        let parties = others
            .into_iter()
            .filter(|it| linked.contains(it.media()) && !it.is_on_main());
        let parties: Vec<_> = parties.collect();
        hosts.retain(|host| {
            let mut own = owns.iter().filter(|it| it.media() == host.media);
            own.any(|own| parties.iter().any(|it| own.linked_to.contains(it.media())))
        });
        let owns = owns
            .into_iter()
            .filter(|it| hosts.iter().any(|host| host.media == it.media()));
        Cast {
            owns: owns.collect(),
            hosts,
            parties,
        }
    }

    /// What was lined up with the clips among these items, and the first of the clips. Those
    /// without a picture come first, as somebody recorded them for their sound.
    pub fn sounds_to_use(&self, items: &[Id]) -> Vec<SoundToUse> {
        let items = &self.with_all_pieces(items);
        let cast = self.cast(items);
        let mut sounds: Vec<&Recording> = Vec::new();
        for recording in cast.parties.iter().chain(cast.owns.first()) {
            if !sounds.iter().any(|it| it.media() == recording.media()) {
                sounds.push(recording);
            }
        }
        sounds.sort_by_key(|it| it.is_picture());
        let sound = |it: &Recording| SoundToUse {
            item: it.lead.item.id.clone(),
            name: self.name(&it.lead),
            is_used: self.is_heard_alone(items, it.media()),
        };
        sounds.into_iter().map(sound).collect()
    }

    fn is_heard_alone(&self, items: &[Id], good: &str) -> bool {
        let cast = self.cast(items);
        let laid = self.lay_good(&cast, good, None);
        if !laid.is_ok_and(|laid| laid.ops.is_empty()) {
            return false;
        }
        let parts = self.parts(&cast, good);
        parts.fallback.iter().all(|it| parts.cuts(it).is_empty())
            && self.changes(&parts).is_ok_and(|ops| ops.is_empty())
    }

    /// Whether the sound doesn't go with every piece of the picture as they play now, so that they
    /// have to be lined up again first.
    pub fn is_out_of_line(&self, items: &[Id], sound: &str) -> bool {
        let good = self.find(sound).map(|spot| media_of(&spot));
        let cast = self.cast(&self.with_all_pieces(items));
        good.is_some_and(|good| self.lay_good(&cast, good, None).is_err())
    }

    /// One recording is heard. It is cut along the pieces of the picture that stays, each linked
    /// to its own part, so that every edit takes both. The sound of the picture stays where the
    /// good one has nothing.
    pub fn use_sound_of(&self, items: &[Id], sound: &str) -> Planned<Tracked> {
        self.use_sound(items, sound, None)
    }

    pub(super) fn use_sound(
        &self,
        items: &[Id],
        sound: &str,
        heard: Option<&SameSounds>,
    ) -> Planned<Tracked> {
        let sound = self.find(sound).ok_or("Use the sound of one of them.")?;
        let (name, good) = (self.name(&sound), media_of(&sound));
        let mut items = self.with_all_pieces(items);
        let cast = self.cast(&items);
        if !cast.has(good) {
            return Err(format!("{name} isn't lined up with them. {NOT_IN_LINE}"));
        }

        let laid = self.lay_good(&cast, good, heard)?;
        let mut ops = laid.ops;
        items.extend(laid.items);
        let along = Self::new(self.draft(&ops)?);
        let apart_ops = along.sounds_apart(&along.parts(&along.cast(&items), good))?;
        let apart = Self::new(along.draft(&apart_ops)?);
        ops.extend(apart_ops);
        let cuts = apart.cut_at_holes(&mut items, good)?;
        let cut = Self::new(apart.draft(&cuts)?);
        let now = cut.cast(&items);
        let parts = cut.parts(&now, good);
        ops.extend(cuts);
        ops.extend(cut.changes(&parts)?);
        if ops.is_empty() {
            return Err(format!("{name} is the only one that is heard already."));
        }
        self.draft(&ops)?;

        let mut notes = vec![format!("The film uses the sound of {name}.")];
        if let Some(places) = places_of(&parts) {
            let names: Vec<_> = now.hosts.iter().map(|host| host.name.clone()).collect();
            notes.push(format!("The sound of {} stays {places}.", and_list(&names)));
        }
        if !cast.is_own(good) && heard.is_none() {
            notes.extend(now.hosts.iter().filter_map(|host| cut.skipped_note(host)));
        }
        Ok(Tracked {
            plan: Plan::new(ops, format!("Use the sound of {name}")),
            note: Some(notes.join(" ")),
        })
    }

    /// The good sound along the clips. Nothing when it's their own.
    fn lay_good(
        &self,
        cast: &Cast,
        good: &str,
        heard: Option<&SameSounds>,
    ) -> Result<Laid, String> {
        if cast.is_own(good) {
            return Ok(Laid::default());
        }
        let sounds = cast.parties.iter().filter(|it| it.media() == good);
        let sounds: Vec<_> = sounds.collect();
        let mut with = HashMap::new();
        for host in &cast.hosts {
            if let Some(same) = heard.and_then(|heard| heard.between(host.media, good)) {
                with.insert(host.media, same);
                continue;
            }
            match self.known(&host.picture, &sounds) {
                Known::Right(same) => drop(with.insert(host.media, same)),
                Known::Nowhere => {}
                Known::OutOfLine => return Err(NOT_IN_LINE.to_owned()),
            }
        }
        let between = |host: &str, _: &str| with.get(host).copied();
        let laid = self.lay_along(&cast.hosts, &sounds, &between)?;
        if laid.media.is_empty() {
            return Err(NOT_IN_LINE.to_owned());
        }
        Ok(laid)
    }

    fn parts<'a>(&self, cast: &Cast<'a>, good: &str) -> Parts<'a> {
        let heard = |of: &[&Recording<'a>]| {
            let members = of.iter().flat_map(|it| &it.members);
            let heard = members.filter(|spot| sound_media(self.project(), spot.item).is_some());
            heard.copied().collect::<Vec<Spot>>()
        };
        let owns: Vec<_> = cast.owns.iter().collect();
        let (sounds, others): (Vec<_>, Vec<_>) =
            cast.parties.iter().partition(|it| it.media() == good);
        let (sounds, fallback) = match cast.is_own(good) {
            true => (owns, Vec::new()),
            false => (sounds, heard(&owns)),
        };
        let sounds: Vec<Spot> = sounds.into_iter().flat_map(Recording::sounds).collect();
        let span = |spot: &Spot| (spot.start, spot.end());
        let fade = round(CROSSFADE * self.fps()).max(1.0);
        let holes = holes(
            fallback.iter().map(span).collect(),
            sounds.iter().map(span).collect(),
            LEAST.max(2.0 * fade + 1.0),
        );
        Parts {
            good: sounds,
            fallback,
            others: heard(&others),
            holes,
            fade,
        }
    }

    /// A clip that is only heard in part gets its sound beside it, so that its picture stays whole.
    fn sounds_apart(&self, parts: &Parts) -> Result<Vec<Op>, String> {
        let clips = parts
            .fallback
            .iter()
            .filter(|spot| spot.item.item_type == ItemType::Clip && !parts.cuts(spot).is_empty());
        let mut taken = taken_ids(self.project());
        let (mut ops, mut desk) = (Vec::new(), None);
        for clip in clips {
            let now = desk.as_ref().unwrap_or(self);
            let apart = now.detach_audio(&clip.item.id, &mut taken, DetachTo::default())?;
            desk = Some(Self::new(now.draft(&apart.plan.ops)?));
            ops.extend(apart.plan.ops);
        }
        Ok(ops)
    }

    /// `items` gets the new pieces too.
    fn cut_at_holes(&self, items: &mut Vec<Id>, good: &str) -> Result<Vec<Op>, String> {
        let parts = self.parts(&self.cast(items), good);
        let mut taken = taken_ids(self.project());
        let mut ops = Vec::new();
        for spot in &parts.fallback {
            let (mut piece, mut from) = (spot.item.id.clone(), spot.start);
            for cut in parts.cuts(spot) {
                self.editable(&spot.item.id)?;
                let next = unique_id(&spot.item.id, &mut taken);
                let split = SplitItem {
                    solo: Some(true),
                    ..SplitItem::new(piece, cut - from, next.clone())
                };
                ops.push(split.into());
                items.push(next.clone());
                (piece, from) = (next, cut);
            }
        }
        Ok(ops)
    }

    /// What is muted, faded and linked once every item is heard as a whole or not at all.
    fn changes(&self, parts: &Parts) -> Result<Vec<Op>, String> {
        let mut changes: IndexMap<&Id, Object> = IndexMap::new();
        let mut change = |item: &Id, set: Object| {
            let id = self.find(item).map(|spot| &spot.item.id);
            if let Some(id) = id.filter(|_| !set.is_empty()) {
                changes.entry(id).or_default().extend(set);
            }
        };
        for spot in &parts.others {
            change(&spot.item.id, muting(true));
        }
        for spot in &parts.fallback {
            let set = parts.hole_of(spot).map_or_else(
                || muting(true),
                |hole| {
                    let (from, to) = hole.filled(parts.fade);
                    let begins = hole.is_after && [from, hole.from].contains(&spot.start);
                    let ends = hole.is_before && [to, hole.to].contains(&spot.end());
                    fades(spot.item, (begins, ends), parts.fade)
                },
            );
            change(&spot.item.id, set);
        }
        for spot in &parts.good {
            if spot.item.mute == Some(true) {
                change(&spot.item.id, muting(false));
            }
            let mut holes = parts.holes.iter();
            let begins = holes.any(|hole| hole.is_before && hole.to == spot.start);
            let mut holes = parts.holes.iter();
            let ends = holes.any(|hole| hole.is_after && hole.from == spot.end());
            change(&spot.item.id, fades(spot.item, (begins, ends), parts.fade));
            change(&spot.item.id, parts.healed(spot));
        }

        let mut ops = Vec::new();
        for (item, set) in changes {
            self.editable(item)?;
            ops.extend(Plan::new(vec![update_item(item, set)], "").alone(item).ops);
        }
        Ok(ops)
    }
}

/// "at the start and the end": where the sound of the picture is still heard.
fn places_of(parts: &Parts) -> Option<String> {
    let start = parts.fallback.iter().map(|spot| spot.start);
    let start = start.fold(f64::INFINITY, f64::min);
    let end = parts.fallback.iter().map(Spot::end).fold(0.0, f64::max);
    let at_start = parts.holes.iter().any(|hole| hole.from == start);
    let at_end = parts.holes.iter().any(|hole| hole.to == end);
    let is_between = |hole: &Hole| hole.from != start && hole.to != end;
    let between = parts.holes.iter().any(is_between);
    if at_start && at_end && !between {
        return Some("at the start and the end".to_owned());
    }
    let places = [
        (at_start, "at the start"),
        (between, "in the gaps"),
        (at_end, "at the end"),
    ];
    let places = places.iter().filter(|(is_so, _)| *is_so);
    let places: Vec<&str> = places.map(|(_, place)| *place).collect();
    let (last, first) = places.split_last()?;
    Some(match first {
        [] => (*last).to_owned(),
        first => format!("{} and {last}", first.join(", ")),
    })
}

fn muting(is_muted: bool) -> Object {
    let fields = match is_muted {
        true => Fields::new().flag("mute", true),
        false => Fields::new().null("mute"),
    };
    fields.into_object()
}

/// A short fade at each edge that is said, unless there is one or no room for it.
fn fades(item: &Item, (begins, ends): (bool, bool), fade: Frame) -> Object {
    let (fade_in, fade_out) = (
        item.fade_in.unwrap_or_default(),
        item.fade_out.unwrap_or_default(),
    );
    let has_room = |other: Frame| other + fade <= item.duration;
    Fields::new()
        .when(begins && fade_in < fade && has_room(fade_out), |it| {
            it.number("fadeIn", fade)
        })
        .when(ends && fade_out < fade && has_room(fade_in), |it| {
            it.number("fadeOut", fade)
        })
        .into_object()
}

impl<'a> Recording<'a> {
    /// Its items that are heard, or would be. A clip whose sound lies apart isn't among them.
    fn sounds(&self) -> Vec<Spot<'a>> {
        let is_sound = |it: &&Spot| it.item.item_type == ItemType::Audio;
        let apart: Vec<_> = self.members.iter().filter(is_sound).copied().collect();
        if apart.is_empty() {
            vec![self.lead]
        } else {
            apart
        }
    }
}

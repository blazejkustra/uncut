//! Which of several recordings is heard: the best one, and another where that one has nothing.

use indexmap::IndexMap;
use uncut_compat::number::round;
use uncut_model::{Frame, Id, Item, ItemType, Object, Op, SplitItem};

use super::Recording;
use crate::arrange::{link_set, taken_ids, unique_id, update_item};
use crate::links::link_names;
use crate::plan::desk::{Desk, Spot};
use crate::plan::detach::DetachTo;
use crate::plan::fields::Fields;
use crate::plan::{Plan, Planned, Tracked};
use crate::sound::sound_media;

/// Shorter stretches with or without the good sound aren't worth a cut.
const LEAST: Frame = 5.0;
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
    /// The clip that stays, when the good sound is another recording.
    picture: Option<Spot<'a>>,
    holes: Vec<Hole>,
    fade: Frame,
}

impl Parts<'_> {
    /// Where an item has to be cut so that each part of it is either heard or not.
    fn cuts(&self, spot: &Spot) -> Vec<Frame> {
        let filled = self.holes.iter().map(|hole| hole.filled(self.fade));
        let edges = filled.flat_map(|(from, to)| [from, to]);
        let within = edges.filter(|edge| spot.start < *edge && *edge < spot.end());
        within.collect()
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

impl Desk {
    /// The recordings among these items that play at the same time. Those without a picture come
    /// first, as somebody recorded them for their sound.
    pub fn sounds_to_use(&self, items: &[Id]) -> Vec<SoundToUse> {
        let takes = self.takes(items).unwrap_or_default();
        let Some((stays, others)) = takes.split_first() else {
            return Vec::new();
        };
        let at_the_same_time = others.iter().filter(|other| other.shares_time_with(stays));
        let mut sounds: Vec<&Recording> = Vec::new();
        for recording in at_the_same_time.chain([stays]) {
            if !sounds
                .iter()
                .any(|known| known.media() == recording.media())
            {
                sounds.push(recording);
            }
        }
        if sounds.len() < 2 {
            return Vec::new();
        }
        sounds.sort_by_key(|it| it.lead.item.item_type == ItemType::Clip);
        let sound = |it: &Recording| SoundToUse {
            item: it.lead.item.id.clone(),
            name: self.name(&it.lead),
            is_used: self.is_heard_alone(items, it.media()),
        };
        sounds.into_iter().map(sound).collect()
    }

    /// The recordings of these items, also those that a link already joins.
    fn takes(&self, items: &[Id]) -> Result<Vec<Recording<'_>>, String> {
        let mut takes = Vec::new();
        for recording in self.all_recordings(items)? {
            let mut of_media: IndexMap<Option<&Id>, Vec<Spot>> = IndexMap::new();
            for spot in recording.members {
                let media = spot.item.media.as_ref();
                of_media.entry(media).or_default().push(spot);
            }
            for members in of_media.into_values() {
                let lead = self.lead(&members);
                takes.extend(lead.map(|lead| Recording { lead, members }));
            }
        }
        takes.sort_by_key(Recording::rank);
        Ok(takes)
    }

    fn is_heard_alone(&self, items: &[Id], good: &str) -> bool {
        self.parts(items, good).is_ok_and(|parts| {
            parts.fallback.iter().all(|it| parts.cuts(it).is_empty())
                && self.changes(&parts).is_ok_and(|ops| ops.is_empty())
        })
    }

    /// One recording is heard and linked to the picture that stays, so that a cut goes through
    /// both. The sound of the picture stays where the good one has nothing.
    pub fn use_sound_of(&self, items: &[Id], sound: &str) -> Planned<Tracked> {
        let all = self.takes(items)?;
        let has_it = |it: &&Recording| it.members.iter().any(|it| it.item.id == sound);
        let good = all.iter().find(has_it);
        let good = good.ok_or("Use the sound of one of them.")?;
        let name = self.name(&good.lead);
        let mut items = items.to_vec();

        let mut ops = self.sounds_apart(&items, good.media())?;
        let apart = Self::new(self.draft(&ops)?);
        let cuts = apart.cut_at_holes(&mut items, good.media())?;
        let cut = Self::new(apart.draft(&cuts)?);
        let parts = cut.parts(&items, good.media())?;
        ops.extend(cuts);
        ops.extend(cut.changes(&parts)?);
        if ops.is_empty() {
            return Err(format!("{name} is the only one that is heard already."));
        }
        self.draft(&ops)?;

        let mut note = format!("The film uses the sound of {name}.");
        if let Some(places) = places_of(&parts) {
            let other = self.name(&all[0].lead);
            note.push_str(&format!(" The sound of {other} stays {places}."));
        }
        Ok(Tracked {
            plan: Plan::new(ops, format!("Use the sound of {name}")),
            note: Some(note),
        })
    }

    fn parts(&self, items: &[Id], good: &str) -> Result<Parts<'_>, String> {
        let all = self.takes(items)?;
        let stays = &all[0];
        let is_heard = |spot: &Spot| sound_media(self.project(), spot.item).is_some();
        let heard_of = |is_it: &dyn Fn(&str) -> bool| {
            let recordings = all.iter().filter(|it| is_it(it.media()));
            let members = recordings.flat_map(|it| &it.members);
            let heard = members.filter(|spot| is_heard(spot)).copied();
            heard.collect::<Vec<Spot>>()
        };
        let own = Some(stays.media()).filter(|media| *media != good);
        let fallback = heard_of(&|media| own == Some(media));
        let others = heard_of(&|media| media != good && own != Some(media));
        let sounds = all.iter().filter(|it| it.media() == good);
        let sounds: Vec<Spot> = sounds.flat_map(Recording::sounds).collect();
        let clips = stays.members.iter().filter(|_| own.is_some());
        let mut clips = clips.filter(|it| it.item.item_type == ItemType::Clip);
        let span = |spot: &Spot| (spot.start, spot.end());
        let fade = round(CROSSFADE * self.fps()).max(1.0);
        let holes = holes(
            fallback.iter().map(span).collect(),
            sounds.iter().map(span).collect(),
            LEAST.max(2.0 * fade + 1.0),
        );
        Ok(Parts {
            picture: clips.next().copied(),
            good: sounds,
            fallback,
            others,
            holes,
            fade,
        })
    }

    /// A clip that is only heard in part gets its sound beside it, so that its picture stays whole.
    fn sounds_apart(&self, items: &[Id], good: &str) -> Result<Vec<Op>, String> {
        let parts = self.parts(items, good)?;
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
        let parts = self.parts(items, good)?;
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
                    let begins = hole.is_after && spot.start == from;
                    let ends = hole.is_before && spot.end() == to;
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
        let mut leaving = Vec::new();
        if let Some(picture) = &parts.picture {
            let joins = |it: &&Spot| it.start < picture.end() && picture.start < it.end();
            let joining: Vec<Spot> = parts.good.iter().filter(joins).copied().collect();
            for (item, set) in self.joined(picture, &joining) {
                change(item, set);
            }
            let joining = joining.iter().map(|spot| spot.item.id.as_str());
            leaving = self.unlink_left_alone(&joining.collect());
        }

        let mut ops = Vec::new();
        for (item, set) in changes {
            self.editable(item)?;
            ops.extend(Plan::new(vec![update_item(item, set)], "").alone(item).ops);
        }
        ops.extend(leaving);
        Ok(ops)
    }

    /// What links these sounds to a picture, by item.
    fn joined<'a>(&self, picture: &Spot<'a>, sounds: &[Spot<'a>]) -> Vec<(&'a Id, Object)> {
        let own = picture.item.link.as_ref().filter(|link| !link.is_empty());
        let link = own.cloned();
        let link = link.unwrap_or_else(|| unique_id("link", &mut link_names(self.project())));
        let all = std::iter::once(picture).chain(sounds);
        let outside = all.filter(|spot| spot.item.link.as_ref() != Some(&link));
        let join = |spot: &Spot<'a>| (&spot.item.id, link_set(Some(&link), spot.item));
        outside.map(join).collect()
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

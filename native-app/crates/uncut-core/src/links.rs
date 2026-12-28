//! Which clips and sounds belong together.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use indexmap::IndexMap;
use rustc_hash::{FxHashMap, FxHashSet};
use uncut_compat::number::round;
use uncut_model::timeline::Starts;
use uncut_model::{Frame, Item, ItemType, Op, Project, Track, UpdateItem};

use crate::arrange::{all_items, link_set, unique_id};

/// An item and the track it's on.
#[derive(Clone, Copy, Debug)]
pub struct Placed<'a> {
    pub item: &'a Item,
    pub track: &'a Track,
}

impl Placed<'_> {
    pub(crate) fn is_locked(&self) -> bool {
        self.item.locked == Some(true) || self.track.locked == Some(true)
    }
}

/// The links between the items of a timeline.
#[derive(Debug, Default)]
pub struct Links<'a> {
    link_of: FxHashMap<&'a str, Link<'a>>,
    /// In track order.
    members: IndexMap<Link<'a>, Vec<Placed<'a>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Link<'a> {
    Named(&'a str),
    /// The one-way links of old projects, to the item with this id.
    To(&'a str),
}

impl<'a> Links<'a> {
    pub fn new(tracks: &'a [Arc<Track>]) -> Self {
        let named: FxHashMap<_, _> = placed(tracks)
            .filter_map(|placed| Some((placed.item.id.as_str(), name_of(placed.item)?)))
            .collect();
        let followed: FxHashSet<_> = placed(tracks)
            .filter(|placed| name_of(placed.item).is_none())
            .filter_map(|placed| followed_by(placed.item))
            .collect();
        let link = |item: &'a Item| {
            if let Some(name) = name_of(item) {
                return Some(Link::Named(name));
            }
            if let Some(leader) = followed_by(item) {
                let name = named.get(leader).copied();
                return Some(name.map_or(Link::To(leader), Link::Named));
            }
            let id = item.id.as_str();
            followed.contains(id).then_some(Link::To(id))
        };
        let mut members: IndexMap<_, Vec<_>> = IndexMap::new();
        for placed in placed(tracks) {
            if let Some(link) = link(placed.item) {
                members.entry(link).or_default().push(placed);
            }
        }
        members.retain(|_, members| members.len() > 1);
        let link_of = members
            .iter()
            .flat_map(|(link, members)| {
                let ids = members.iter().map(|placed| placed.item.id.as_str());
                ids.map(|id| (id, *link))
            })
            .collect();
        Self { link_of, members }
    }

    /// The items linked to this one, in track order, without itself.
    pub fn mates(&self, id: &str) -> impl Iterator<Item = Placed<'a>> {
        let members = self.link_of.get(id).and_then(|link| self.members.get(link));
        let members = members.into_iter().flatten().copied();
        members.filter(move |placed| placed.item.id != id)
    }

    /// How many frames later an item plays the same media than its mate. None without a mate that
    /// plays it at the same speed. `starts`: where the items of the timeline start.
    pub fn drift(&self, id: &str, starts: &Starts) -> Option<Frame> {
        let members = self.members.get(self.link_of.get(id)?)?;
        let item = members.iter().find(|placed| placed.item.id == id)?.item;
        let speed = |item: &Item| item.speed.unwrap_or(1.0);
        let is_comparable = |mate: &&Item| {
            can_drift(mate)
                && mate.media == item.media
                && mate.is_reversed() == item.is_reversed()
                && speed(mate) == speed(item)
        };
        let mates = self.mates(id).map(|placed| placed.item);
        let mate = mates
            .filter(is_comparable)
            .min_by_key(|mate| mate.item_type == item.item_type)?;
        let offset = |item: &Item| {
            let start = starts.get(item.id.as_str()).copied().unwrap_or(0.0);
            start - item.in_frame.unwrap_or(0.0) / speed(item)
        };
        can_drift(item).then(|| round(offset(item) - offset(mate)))
    }

    /// The id of an item that is linked.
    pub(crate) fn member_id(&self, id: &str) -> Option<&'a str> {
        self.link_of.get_key_value(id).map(|(id, _)| *id)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// The items of each link.
    pub(crate) fn groups(&self) -> impl Iterator<Item = &[Placed<'a>]> {
        self.members.values().map(Vec::as_slice)
    }
}

/// The names of the links in use, those in sequences too.
pub(crate) fn link_names(project: &Project) -> HashSet<String> {
    all_items(project)
        .filter_map(|item| name_of(item).map(str::to_owned))
        .collect()
}

/// The ops that turn the one-way links of an old project into links. Nothing that plays changes. A
/// link with something locked in it stays as it is.
pub fn legacy_link_ops(project: &Project) -> Vec<Op> {
    let links = Links::new(&project.tracks);
    let mut taken = link_names(project);
    let mut ops = Vec::new();
    for (link, members) in &links.members {
        if matches!(link, Link::Named(_)) || members.iter().any(Placed::is_locked) {
            continue;
        }
        let name = unique_id("link", &mut taken);
        let set = |placed: &Placed| {
            let set = link_set(Some(&name), placed.item);
            Op::from(UpdateItem::new(placed.item.id.clone(), set))
        };
        ops.extend(members.iter().map(set));
    }
    ops
}

fn placed(tracks: &[Arc<Track>]) -> impl Iterator<Item = Placed<'_>> {
    tracks
        .iter()
        .flat_map(|track| track.items.iter().map(move |item| Placed { item, track }))
}

/// The link of an item.
pub(crate) fn name_of(item: &Item) -> Option<&str> {
    item.link.as_deref().filter(|name| !name.is_empty())
}

/// Whether a clip or a sound plays its media from a point that can be compared.
pub(crate) fn can_drift(item: &Item) -> bool {
    matches!(item.item_type, ItemType::Clip | ItemType::Audio)
        && item.media.as_ref().is_some_and(|media| !media.is_empty())
        && item.speed_keys.as_ref().is_none_or(Vec::is_empty)
}

fn followed_by(item: &Item) -> Option<&str> {
    item.linked_to.as_deref().filter(|id| !id.is_empty())
}

/// Finds what else is heard where a clip plays: the microphone of a take, a detached sound.
#[derive(Debug, Default)]
pub struct SoundParts<'a> {
    links: Links<'a>,
    groups: HashMap<&'a str, Vec<Placed<'a>>>,
}

impl<'a> SoundParts<'a> {
    pub fn new(tracks: &'a [Arc<Track>]) -> Self {
        let mut groups: HashMap<_, Vec<_>> = HashMap::new();
        for placed in placed(tracks).filter(may_sound) {
            if let Some(group) = group_of(placed.item) {
                groups.entry(group).or_default().push(placed);
            }
        }
        Self {
            links: Links::new(tracks),
            groups,
        }
    }

    /// The other clips and sounds off the main track that sound with an item, best first: linked
    /// ones before those of its group, then microphones, sounds and pictures.
    pub fn of(&self, item: &Item) -> Vec<&'a Item> {
        let linked = self.links.mates(&item.id).filter(may_sound);
        let linked: Vec<_> = linked
            .filter(|_| item.item_type != ItemType::Audio)
            .collect();
        let group = group_of(item).and_then(|group| self.groups.get(group));
        let grouped = group.into_iter().flatten().copied();
        let grouped: Vec<_> = grouped
            .filter(|placed| placed.item.id != item.id)
            .filter(|placed| !linked.iter().any(|other| other.item.id == placed.item.id))
            .collect();
        let mut parts = linked;
        parts.sort_by_key(kind_rank);
        let linked = parts.len();
        parts.extend(grouped);
        parts[linked..].sort_by_key(kind_rank);
        parts.into_iter().map(|placed| placed.item).collect()
    }

    /// The part of another recording that says the words of an item: one that is heard, else any
    /// when the own sound isn't heard either. None when the item says them itself.
    pub fn speaker(&self, item: &Item, has_words: impl Fn(&Item) -> bool) -> Option<&'a Item> {
        let is_heard = |part: &Item| part.mute != Some(true);
        let parts = self.of(item);
        let is_own = |part: &Item| part.media == item.media;
        let others = parts.iter().filter(|part| !is_own(part) && has_words(part));
        let others: Vec<_> = others.copied().collect();
        if let Some(heard) = others.iter().find(|part| is_heard(part)) {
            return Some(heard);
        }
        let is_own_heard =
            is_heard(item) || parts.iter().any(|part| is_own(part) && is_heard(part));
        others
            .first()
            .copied()
            .filter(|_| !(has_words(item) && is_own_heard))
    }
}

fn may_sound(placed: &Placed) -> bool {
    let is_media = matches!(placed.item.item_type, ItemType::Audio | ItemType::Clip);
    is_media && !placed.track.is_main()
}

fn group_of(item: &Item) -> Option<&str> {
    item.group.as_deref().filter(|group| !group.is_empty())
}

fn kind_rank(placed: &Placed) -> u8 {
    let names = [Some(&placed.track.name), placed.item.name.as_ref()];
    if names.into_iter().flatten().any(|name| names_a_voice(name)) {
        0
    } else if placed.item.item_type == ItemType::Audio {
        1
    } else {
        2
    }
}

fn names_a_voice(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("voice") || name.contains("mic")
}

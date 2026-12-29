use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use uncut_compat::number::round;
use uncut_model::timeline::fits_track;
use uncut_model::{Frame, Id, InsertItem, Item, ItemType, JsonField, Object, Op, Track, TrackKind};

use super::desk::{Desk, Spot, home_kind};
use super::fields::NewTrack;
use super::pairs::is_empty_for_clip_sounds;
use super::room::track_name;
use super::{Plan, Planned};
use crate::arrange::{group_around, taken_ids, unique_id, without_number};
use crate::links::link_names;

/// An item on the clipboard, as it was when it was copied.
#[derive(Clone, Debug, PartialEq)]
pub struct Copied {
    pub item: Arc<Item>,
    pub track: Id,
    /// The kind of track it goes on when its own is gone or taken.
    pub kind: TrackKind,
    pub is_main: bool,
    /// Frames after the first item copied with it.
    pub offset: Frame,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pasted {
    pub plan: Plan,
    /// The new items, which end up selected.
    pub items: Vec<Id>,
}

impl Desk {
    /// Every frame where something starts or ends, and the first one, in the order of time.
    pub fn edit_points(&self) -> Vec<Frame> {
        let spots = self.spots();
        let spots = spots.filter(|spot| spot.item.item_type != ItemType::Captions);
        let ends = spots.flat_map(|spot| [spot.start, spot.end()]);
        let mut points: Vec<_> = [0.0].into_iter().chain(ends).collect();
        points.sort_by(f64::total_cmp);
        points.dedup();
        points
    }

    pub fn next_edit_point(&self, frame: Frame) -> Option<Frame> {
        let frame = round(frame);
        self.edit_points().into_iter().find(|point| *point > frame)
    }

    pub fn previous_edit_point(&self, frame: Frame) -> Option<Frame> {
        let frame = round(frame);
        self.edit_points().into_iter().rfind(|point| *point < frame)
    }

    /// The selected items for the clipboard, in the order of time. Captions can't be copied.
    pub fn copy(&self, items: &[Id]) -> Vec<Copied> {
        let mut spots = self.copyable(items);
        spots.sort_by(|one, other| one.start.total_cmp(&other.start));
        let first = spots.first().map_or(0.0, |spot| spot.start);
        let copy = |spot: &Spot| Copied {
            item: Arc::clone(spot.item),
            track: spot.track.id.clone(),
            kind: if spot.is_main() {
                home_kind(spot.item.item_type)
            } else {
                spot.track.kind
            },
            is_main: spot.is_main(),
            offset: spot.start - first,
        };
        spots.iter().map(copy).collect()
    }

    fn copyable(&self, items: &[Id]) -> Vec<Spot<'_>> {
        let mut spots = self.find_all(items);
        spots.retain(|spot| spot.item.item_type != ItemType::Captions);
        spots
    }

    /// Pastes copied items at a frame. Clips from the main track are inserted there after the clip
    /// under it. The others go on their own track when that has room, else on another of its kind,
    /// else on a new one. Transitions aren't copied, and items that were linked or grouped with
    /// each other are again, among themselves.
    pub fn paste(&self, copied: &[Copied], frame: Frame) -> Planned<Pasted> {
        if copied.is_empty() {
            return Err("Copy an item first (⌘C).".to_owned());
        }
        let mut paste = Paste::new(self, copied, round(frame).max(0.0));
        for copy in copied {
            paste.add(copy);
        }
        let summary = match &paste.items[..] {
            [only] => format!("Paste {only}"),
            items => format!("Paste {} items", items.len()),
        };
        Ok(Pasted {
            plan: Plan::new(paste.ops, summary),
            items: paste.items,
        })
    }

    /// Copies a selection to right after its end. None when nothing in it can be copied.
    pub fn duplicate(&self, items: &[Id]) -> Option<Planned<Pasted>> {
        let copied = self.copy(items);
        let ends = self.copyable(items).into_iter().map(|spot| spot.end());
        let end = ends.fold(f64::NEG_INFINITY, f64::max);
        (!copied.is_empty()).then(|| self.paste(&copied, end))
    }
}

/// A paste under way.
struct Paste<'a> {
    desk: &'a Desk,
    copied: &'a [Copied],
    at: Frame,
    /// The main track, when it takes clips, and where the next one goes on it.
    main: Option<&'a Track>,
    main_index: usize,
    tracks: Vec<Arc<Track>>,
    /// Where the items on the timeline are once the pasted clips have pushed them.
    starts: HashMap<&'a str, Frame>,
    /// What this paste has put on each track.
    claimed: HashMap<Id, Vec<(Frame, Frame)>>,
    /// Tracks it put sounds of clips on.
    sound_tracks: HashSet<Id>,
    /// New names for old ones.
    links: HashMap<&'a str, String>,
    groups: HashMap<&'a str, String>,
    /// How far from their place the clips on the main track land, by their link.
    shifts: HashMap<&'a str, Frame>,
    taken: HashSet<Id>,
    ops: Vec<Op>,
    items: Vec<Id>,
}

impl<'a> Paste<'a> {
    fn new(desk: &'a Desk, copied: &'a [Copied], at: Frame) -> Self {
        let project = desk.project();
        let main_lane = desk.main_lane();
        let on_main: Vec<_> = main_lane
            .into_iter()
            .flat_map(|lane| desk.spots_on(lane))
            .collect();
        let main_index = on_main.iter().filter(|spot| spot.start < at).count();
        let main = main_lane.map(|lane| &*project.tracks[lane]);
        let mut paste = Self {
            desk,
            copied,
            at,
            main: main.filter(|main| main.locked != Some(true)),
            main_index,
            tracks: project.tracks.clone(),
            starts: desk
                .spots()
                .map(|spot| (spot.item.id.as_str(), spot.start))
                .collect(),
            claimed: HashMap::new(),
            sound_tracks: HashSet::new(),
            links: shared_links(desk, copied),
            groups: HashMap::new(),
            shifts: HashMap::new(),
            taken: taken_ids(project),
            ops: Vec::new(),
            items: Vec::new(),
        };
        paste.place_on_main(&on_main);
        paste
    }

    fn goes_on_main(&self, copy: &Copied) -> bool {
        let fits = |main: &Track| fits_track(copy.item.item_type, main);
        copy.is_main && self.main.is_some_and(fits)
    }

    /// Where the pasted clips land on the main track, and what is linked to those they push.
    fn place_on_main(&mut self, on_main: &[Spot<'a>]) {
        let before = self
            .main_index
            .checked_sub(1)
            .map(|before| &on_main[before]);
        let first = before.map_or(0.0, Spot::end);
        let mut landing = first;
        for copy in self.copied {
            if !self.goes_on_main(copy) {
                continue;
            }
            if let Some(link) = link_of(&copy.item) {
                self.shifts.insert(link, landing - (self.at + copy.offset));
            }
            landing += copy.item.duration;
        }
        let pushed = landing - first;
        if pushed == 0.0 {
            return;
        }
        let desk = self.desk;
        for later in &on_main[self.main_index..] {
            for mate in desk.mates(&later.item.id).filter(|mate| !mate.is_main()) {
                self.starts.insert(&mate.item.id, mate.start + pushed);
            }
        }
    }

    fn add(&mut self, copy: &'a Copied) {
        let old = &copy.item;
        let id = unique_id(without_number(&old.id), &mut self.taken);
        self.items.push(id.clone());
        let mut item = self.renamed(old, &id);
        if let Some(main) = self.main.filter(|_| self.goes_on_main(copy)) {
            let op = InsertItem {
                index: Some(self.main_index as f64),
                ..InsertItem::new(main.id.clone(), item)
            };
            self.ops.push(op.into());
            self.main_index += 1;
            return;
        }
        let shift = link_of(old).and_then(|link| self.shifts.get(link));
        let from = self.at + copy.offset + shift.copied().unwrap_or(0.0);
        let to = from + old.duration;
        let is_clip_sound = self.is_clip_sound(old);
        let found = self.track_for(copy, (from, to), is_clip_sound);
        let track = found.unwrap_or_else(|| self.add_track(copy.kind));
        if is_clip_sound {
            self.sound_tracks.insert(track.clone());
        }
        self.claimed
            .entry(track.clone())
            .or_default()
            .push((from, to));
        item.insert("start".to_owned(), uncut_compat::json::number(from));
        self.ops.push(InsertItem::new(track, item).into());
    }

    /// The item with a new id, link and group, and without what ties it to its old place.
    fn renamed(&mut self, old: &'a Item, id: &str) -> Object {
        let mut item = match old.to_value() {
            serde_json::Value::Object(item) => item,
            _ => Object::new(),
        };
        for key in ["transitionIn", "start", "gap", "group", "link"] {
            item.shift_remove(key);
        }
        item.insert("id".to_owned(), id.into());
        if let Some(group) = old.group.as_deref().filter(|group| !group.is_empty()) {
            let new = self.groups.entry(group);
            let new = new.or_insert_with(|| group_around(self.desk.project(), id, &[]));
            item.insert("group".to_owned(), new.as_str().into());
        }
        if let Some(link) = link_of(old).and_then(|link| self.links.get(link)) {
            item.insert("link".to_owned(), link.as_str().into());
        }
        item
    }

    /// Whether it's a sound pasted with the clip it belongs to.
    fn is_clip_sound(&self, item: &Item) -> bool {
        let is_shared = link_of(item).is_some_and(|link| self.links.contains_key(link));
        let mut copied = self.copied.iter();
        is_shared
            && item.item_type == ItemType::Audio
            && copied.any(|other| {
                other.item.item_type == ItemType::Clip
                    && other.item.link == item.link
                    && other.item.media == item.media
            })
    }

    fn track_for(&self, copy: &Copied, stretch: (Frame, Frame), is_clip_sound: bool) -> Option<Id> {
        let has_room = |track: &&Arc<Track>| {
            !track.is_main()
                && track.locked != Some(true)
                && fits_track(copy.item.item_type, track)
                && self.is_free(track, stretch)
        };
        let mut tracks = self.tracks.iter();
        let own = tracks.find(|track| track.id == copy.track && !track.is_main());
        if let Some(own) = own.filter(has_room) {
            return Some(own.id.clone());
        }
        let find = |accepts: &dyn Fn(&Track) -> bool| {
            let mut tracks = self.tracks.iter();
            tracks.find(|track| accepts(track) && has_room(track))
        };
        let holds_sounds = |track: &Track| {
            self.sound_tracks.contains(&track.id) || self.desk.holds_clip_sounds(track)
        };
        let is_unused = |track: &Track| {
            is_empty_for_clip_sounds(track) && !self.claimed.contains_key(&track.id)
        };
        let other = if is_clip_sound {
            find(&holds_sounds).or_else(|| find(&is_unused))
        } else {
            find(&|_| true)
        };
        other.map(|track| track.id.clone())
    }

    fn is_free(&self, track: &Track, (from, to): (Frame, Frame)) -> bool {
        let apart = |start: Frame, end: Frame| end <= from || to <= start;
        let mut claimed = self.claimed.get(&track.id).into_iter().flatten();
        track.items.iter().all(|item| {
            let start = self.starts.get(item.id.as_str()).copied().unwrap_or(0.0);
            apart(start, start + item.duration)
        }) && claimed.all(|(start, end)| apart(*start, *end))
    }

    fn add_track(&mut self, kind: TrackKind) -> Id {
        let id = unique_id(&kind.to_string(), &mut self.taken);
        let count = self
            .tracks
            .iter()
            .filter(|track| track.kind == kind)
            .count();
        let new = NewTrack {
            id: id.clone(),
            kind,
            name: format!("{} {}", track_name(kind), count + 1),
        };
        let main = self.tracks.iter().position(|track| track.is_main());
        let index = match kind {
            TrackKind::Text => 0,
            TrackKind::Video => main.unwrap_or(0),
            TrackKind::Audio => self.tracks.len(),
        };
        self.ops.push(new.at(index));
        let track = Track::new(id.clone(), kind, new.name, Vec::new());
        self.tracks.insert(index, Arc::new(track));
        id
    }
}

fn link_of(item: &Item) -> Option<&str> {
    item.link.as_deref().filter(|link| !link.is_empty())
}

/// A new name for each link that more than one copied item has.
fn shared_links<'a>(desk: &Desk, copied: &'a [Copied]) -> HashMap<&'a str, String> {
    let links: Vec<_> = copied
        .iter()
        .filter_map(|copy| link_of(&copy.item))
        .collect();
    let mut taken = link_names(desk.project());
    let mut shared = HashMap::new();
    for link in &links {
        let is_shared = links.iter().filter(|other| *other == link).nth(1).is_some();
        if is_shared && !shared.contains_key(link) {
            shared.insert(*link, unique_id("link", &mut taken));
        }
    }
    shared
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use uncut_model::{JsonField, Project};

    use super::*;

    #[test]
    fn a_pasted_pair_is_linked_to_itself() {
        let project = json!({
            "format": "uncut/0", "name": "Small",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "film", "kind": "video", "name": "film.mp4", "path": "media/film.mp4",
                "probe": { "frames": 600, "fps": 30, "hasAudio": true } }],
            "tracks": [
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [{ "id": "a",
                    "type": "clip", "media": "film", "in": 50, "duration": 100, "mute": true, "link": "l" }] },
                { "id": "sound", "kind": "audio", "name": "Audio", "items": [{ "id": "a-sound",
                    "type": "audio", "media": "film", "in": 50, "start": 0, "duration": 100, "link": "l" }] },
            ],
        });
        let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
        let copied = desk.copy(&["a", "a-sound"].map(str::to_owned));
        let pasted = desk.paste(&copied, 160.0).unwrap();
        let after = Desk::new(desk.draft(&pasted.plan.ops).unwrap());
        let link = |item: &str| after.find(item).unwrap().item.link.clone();
        assert_eq!(link(&pasted.items[0]), link(&pasted.items[1]));
        assert_ne!(link(&pasted.items[0]), link("a"));
    }
}

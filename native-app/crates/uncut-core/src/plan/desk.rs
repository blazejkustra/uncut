use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use rustc_hash::FxHashMap;
use uncut_model::timeline::gap_of;
use uncut_model::{Frame, Id, Item, ItemType, Media, Op, Project, Track, TrackKind};

use super::{GONE, locked_track};
use crate::Layout;
use crate::arrange::{try_ops, try_with_links};
use crate::links::Links;
use crate::source::media_of;

/// A project ready to be planned on: where every item is, and what it's linked to. Make one per
/// revision and keep it while a gesture lasts.
#[derive(Debug)]
pub struct Desk {
    project: Arc<Project>,
    layout: Layout,
    /// The track and the place on it of each item.
    places: FxHashMap<Id, Place>,
    mates: OnceLock<HashMap<Id, Vec<Place>>>,
    /// What a plan was checked with last: the window asks for the same ops right after, to draw them.
    last_draft: Mutex<Option<Draft>>,
}

#[derive(Debug)]
struct Draft {
    ops: Vec<Op>,
    project: Arc<Project>,
}

type Place = (usize, usize);

/// An item of a desk with its surroundings.
#[derive(Clone, Copy, Debug)]
pub struct Spot<'a> {
    pub item: &'a Arc<Item>,
    pub track: &'a Arc<Track>,
    /// The place of the track in the project.
    pub lane: usize,
    /// The place of the item on its track. Only on the main track the order means time.
    pub index: usize,
    pub start: Frame,
}

impl Desk {
    pub fn new(project: Arc<Project>) -> Self {
        let count = project.tracks.iter().map(|track| track.items.len()).sum();
        let mut places = FxHashMap::with_capacity_and_hasher(count, Default::default());
        for (lane, track) in project.tracks.iter().enumerate() {
            for (index, item) in track.items.iter().enumerate() {
                places.entry(item.id.clone()).or_insert((lane, index));
            }
        }
        Self {
            layout: Layout::new(&project.tracks),
            places,
            mates: OnceLock::new(),
            last_draft: Mutex::new(None),
            project,
        }
    }

    pub fn project(&self) -> &Arc<Project> {
        &self.project
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn find(&self, item: &str) -> Option<Spot<'_>> {
        self.places.get(item).map(|place| self.spot(*place))
    }

    fn spot(&self, (lane, index): Place) -> Spot<'_> {
        let track = &self.project.tracks[lane];
        Spot {
            item: &track.items[index],
            track,
            lane,
            index,
            start: self.layout.starts(lane)[index],
        }
    }

    /// The item, when it's there and may be edited by hand.
    pub(super) fn editable(&self, item: &str) -> Result<Spot<'_>, String> {
        let spot = self.find(item).ok_or(GONE)?;
        spot.check_unlocked()?;
        Ok(spot)
    }

    /// The items of these ids that are there, each once.
    pub(super) fn find_all(&self, items: &[Id]) -> Vec<Spot<'_>> {
        let mut seen = HashSet::new();
        let found = items.iter().filter_map(|id| self.find(id));
        found.filter(|spot| seen.insert(&spot.item.id)).collect()
    }

    pub fn track(&self, id: &str) -> Option<&Arc<Track>> {
        self.project.tracks.iter().find(|track| track.id == id)
    }

    pub(super) fn lane_of(&self, track: &str) -> Option<usize> {
        let mut tracks = self.project.tracks.iter();
        tracks.position(|other| other.id == track)
    }

    pub(super) fn main_lane(&self) -> Option<usize> {
        self.project.tracks.iter().position(|track| track.is_main())
    }

    /// Every item, in track order.
    pub fn spots(&self) -> impl Iterator<Item = Spot<'_>> {
        let tracks = self.project.tracks.iter().enumerate();
        tracks.flat_map(move |(lane, _)| self.spots_on(lane))
    }

    pub(super) fn spots_on(&self, lane: usize) -> impl DoubleEndedIterator<Item = Spot<'_>> {
        let count = self.project.tracks[lane].items.len();
        (0..count).map(move |index| self.spot((lane, index)))
    }

    /// The items linked to this one, without itself.
    pub fn mates(&self, item: &str) -> impl Iterator<Item = Spot<'_>> {
        let mates = self.mates.get_or_init(|| self.linked_places());
        let places = mates.get(item).into_iter().flatten();
        places.map(|place| self.spot(*place))
    }

    pub fn is_linked(&self, item: &str) -> bool {
        self.mates(item).next().is_some()
    }

    fn linked_places(&self) -> HashMap<Id, Vec<Place>> {
        let links = Links::new(&self.project.tracks);
        let mut mates = HashMap::new();
        for members in links.groups() {
            for member in members {
                let others = members
                    .iter()
                    .filter(|other| other.item.id != member.item.id)
                    .map(|other| self.places[&other.item.id]);
                mates.insert(member.item.id.clone(), others.collect());
            }
        }
        mates
    }

    pub fn media_of(&self, item: &Item) -> Option<&Media> {
        media_of(&self.project, item)
    }

    pub(crate) fn media(&self, id: &str) -> Option<&Arc<Media>> {
        self.project.media.iter().find(|media| media.id == id)
    }

    pub(super) fn fps(&self) -> f64 {
        self.project.canvas.fps
    }

    /// The project after these ops and what follows from them, held to the rules of the timeline,
    /// or why it can't be. What a drag shows, and what makes an edit worth sending.
    pub fn draft(&self, ops: &[Op]) -> Result<Arc<Project>, String> {
        if ops.is_empty() {
            return Ok(Arc::clone(&self.project));
        }
        let mut last = self
            .last_draft
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(last) = last.as_ref().filter(|last| last.ops == ops) {
            return Ok(Arc::clone(&last.project));
        }
        let project = try_with_links(&self.project, ops)?.map_err(cant)?;
        *last = Some(Draft {
            ops: ops.to_vec(),
            project: Arc::clone(&project),
        });
        Ok(project)
    }
}

/// The project after ops, held to the rules of the timeline, or a sentence that says why not.
pub(super) fn try_sentence(project: &Arc<Project>, ops: &[Op]) -> Result<Arc<Project>, String> {
    try_ops(project, ops).map_err(cant)
}

fn cant(why: String) -> String {
    format!("Can't do that: {why}.")
}

impl<'a> Spot<'a> {
    pub fn end(&self) -> Frame {
        self.start + self.item.duration
    }

    pub fn is_main(&self) -> bool {
        self.track.is_main()
    }

    /// The item after it in the order of its track.
    pub(super) fn next(&self) -> Option<&'a Arc<Item>> {
        self.track.items.get(self.index + 1)
    }

    pub(super) fn previous(&self) -> Option<&'a Arc<Item>> {
        self.track.items.get(self.index.checked_sub(1)?)
    }

    /// The item that plays right after it on its track.
    pub(super) fn touching(&self) -> Option<&'a Arc<Item>> {
        if self.is_main() {
            return self.next().filter(|next| gap_of(next) == 0.0);
        }
        let end = self.item.start.unwrap_or(0.0) + self.item.duration;
        let mut items = self.track.items.iter();
        items.find(|other| other.start == Some(end))
    }

    pub(crate) fn is_locked(&self) -> bool {
        self.item.locked == Some(true) || self.track.locked == Some(true)
    }

    pub(super) fn check_unlocked(&self) -> Result<(), String> {
        if self.track.locked == Some(true) {
            return Err(locked_track(self.track));
        }
        if self.item.locked == Some(true) {
            return Err("That item is locked.".to_owned());
        }
        Ok(())
    }

    /// Whether a frame is inside the item, past its first one.
    pub(super) fn is_cut_at(&self, frame: Frame) -> bool {
        self.start < frame && frame < self.end()
    }
}

/// The kind of the tracks an item of this type lives on beside the main track.
pub fn home_kind(item_type: ItemType) -> TrackKind {
    match item_type {
        ItemType::Clip | ItemType::Component | ItemType::Graphic | ItemType::Sequence => {
            TrackKind::Video
        }
        ItemType::Text | ItemType::Captions => TrackKind::Text,
        ItemType::Audio => TrackKind::Audio,
    }
}

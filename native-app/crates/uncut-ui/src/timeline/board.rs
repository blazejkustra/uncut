//! The open project as the timeline draws and drags it: every clip with its place in time. Made
//! once per revision; a drag draws a changed copy of it.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use gpui::SharedString;
use uncut_core::component::DRAWN_COMPONENTS;
use uncut_core::plan::Desk;
use uncut_core::text::without_marks;
use uncut_core::{Layout, Timeline};
use uncut_model::timeline::main_starts;
use uncut_model::{Id, Item, ItemType, Media, MediaKind, Project, Track, TrackKind};

use super::related::Related;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneKind {
    Picture,
    Main,
    Text,
    Sound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipKind {
    Video,
    Speech,
    Music,
    Effect,
    Text,
    Graphic,
    Captions,
    Nested,
}

impl ClipKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Video => "clip",
            Self::Speech => "speech",
            Self::Music => "music",
            Self::Effect => "sound effect",
            Self::Text => "text",
            Self::Graphic => "graphic",
            Self::Captions => "captions",
            Self::Nested => "sequence",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub item: Arc<Item>,
    pub name: SharedString,
    pub kind: ClipKind,
    pub start: f64,
    pub duration: f64,
    /// The first frame of the media that plays.
    pub source_in: f64,
    pub media: Option<Arc<Media>>,
}

impl Clip {
    pub fn id(&self) -> &str {
        &self.item.id
    }

    pub fn end(&self) -> f64 {
        self.start + self.duration
    }

    pub fn holds(&self, frame: f64) -> bool {
        self.start <= frame && frame < self.end()
    }

    pub fn speed(&self) -> f64 {
        self.item.speed.unwrap_or(1.0)
    }

    pub fn is_locked(&self) -> bool {
        self.item.locked == Some(true)
    }

    /// The media's length in project frames, when it plays through time.
    pub fn media_frames(&self) -> Option<f64> {
        let media = self.media.as_ref().filter(|_| self.is_timed())?;
        media.probe.as_ref()?.frames
    }

    /// Stills and drawn items have no first frame that plays.
    pub fn is_timed(&self) -> bool {
        match &self.media {
            Some(media) => media.kind != MediaKind::Image,
            None => self.item.in_frame.is_some(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Lane {
    pub track: Arc<Track>,
    pub kind: LaneKind,
    /// "V1", "A2". Pictures count up from the main track, sounds down from the first.
    pub number: SharedString,
    /// In time order.
    pub clips: Vec<Clip>,
}

impl Lane {
    pub fn id(&self) -> &str {
        &self.track.id
    }

    pub fn is_locked(&self) -> bool {
        self.track.locked == Some(true)
    }

    pub fn is_main(&self) -> bool {
        self.kind == LaneKind::Main
    }

    /// Hidden pictures and muted sounds.
    pub fn is_off(&self) -> bool {
        match self.kind {
            LaneKind::Sound => self.is_muted(),
            _ => self.track.hidden == Some(true),
        }
    }

    pub fn is_muted(&self) -> bool {
        let mixer = self.track.mixer.as_ref();
        mixer.is_some_and(|mixer| mixer.mute == Some(true))
    }

    pub fn is_solo(&self) -> bool {
        let mixer = self.track.mixer.as_ref();
        mixer.is_some_and(|mixer| mixer.solo == Some(true))
    }

    /// The clips that show anywhere from one frame to another.
    pub fn between(&self, from: f64, to: f64) -> &[Clip] {
        let first = self.clips.partition_point(|clip| clip.end() <= from);
        let last = self.clips.partition_point(|clip| clip.start < to);
        &self.clips[first.min(last)..last]
    }

    pub fn is_free(&self, start: f64, duration: f64, except: &[&str]) -> bool {
        let others = self
            .clips
            .iter()
            .filter(|clip| !except.contains(&clip.id()));
        let mut others = others;
        others.all(|clip| start + duration <= clip.start || start >= clip.end())
    }
}

/// Where a clip is while it is dragged.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub id: Id,
    pub lane: usize,
    pub start: f64,
    pub duration: f64,
    pub source_in: f64,
}

/// An empty stretch before an item.
#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    pub track: Id,
    pub next: Id,
    pub from: f64,
    pub to: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct At {
    pub lane: usize,
    pub clip: usize,
}

#[derive(Clone, Debug)]
pub struct Board {
    pub project: Arc<Project>,
    pub lanes: Vec<Lane>,
    pub end: f64,
    pub fps: f64,
    /// What sequences on the main track show, by the item that plays them. The clips count from its
    /// start.
    nested: Arc<HashMap<Id, Vec<Clip>>>,
    places: HashMap<Id, At>,
    related: OnceLock<Related>,
    desk: OnceLock<Arc<Desk>>,
}

impl Board {
    pub fn new(timeline: &Timeline) -> Self {
        let project = timeline.source().clone();
        let layout = Layout::new(&project.tracks);
        let media: HashMap<&str, &Arc<Media>> = project
            .media
            .iter()
            .map(|media| (media.id.as_str(), media))
            .collect();
        let numbers = lane_numbers(&project.tracks);
        let lanes = project.tracks.iter().zip(numbers).enumerate();
        let lanes = lanes.map(|(index, (track, number))| Lane {
            track: track.clone(),
            kind: lane_kind(track),
            number,
            clips: clips_of(track, layout.starts(index), &media),
        });
        let lanes: Vec<Lane> = lanes.collect();
        let nested = Arc::new(shown_by_sequences(&lanes, timeline.project(), &media));
        let fps = project.canvas.fps;
        Self {
            nested,
            ..Self::of(project.clone(), lanes, fps)
        }
    }

    fn of(project: Arc<Project>, lanes: Vec<Lane>, fps: f64) -> Self {
        let places = lanes.iter().enumerate().flat_map(|(lane, row)| {
            let clips = row.clips.iter().enumerate();
            clips.map(move |(clip, it)| (it.item.id.clone(), At { lane, clip }))
        });
        let places = places.collect();
        let clips = lanes.iter().flat_map(|lane| lane.clips.last());
        let end = clips.map(Clip::end).fold(0.0, f64::max);
        Self {
            project,
            lanes,
            end,
            fps,
            nested: Arc::default(),
            places,
            related: OnceLock::new(),
            desk: OnceLock::new(),
        }
    }

    /// The clips that a sequence shows, counted from the start of the item that plays it.
    pub fn shown_by(&self, sequence: &str) -> &[Clip] {
        self.nested.get(sequence).map_or(&[], Vec::as_slice)
    }

    /// What edits of the project are planned on.
    pub fn desk(&self) -> &Desk {
        self.desk
            .get_or_init(|| Arc::new(Desk::new(self.project.clone())))
    }

    pub fn find(&self, id: &str) -> Option<At> {
        self.places.get(id).copied()
    }

    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.find(id).map(|at| self.at(at))
    }

    pub fn at(&self, at: At) -> &Clip {
        &self.lanes[at.lane].clips[at.clip]
    }

    pub fn lane_of(&self, id: &str) -> Option<&Lane> {
        self.find(id).map(|at| &self.lanes[at.lane])
    }

    pub fn main(&self) -> Option<usize> {
        self.lanes.iter().position(Lane::is_main)
    }

    pub fn clips(&self) -> impl Iterator<Item = (&Lane, &Clip)> {
        self.lanes
            .iter()
            .flat_map(|lane| lane.clips.iter().map(move |clip| (lane, clip)))
    }

    /// The items linked to one, without itself.
    pub fn mates<'a>(&'a self, id: &'a str) -> Vec<&'a str> {
        let Some(clip) = self.clip(id) else {
            return Vec::new();
        };
        let related = self.related();
        let link = clip.item.link.as_deref();
        let leader = clip.item.linked_to.as_deref();
        let mut mates: Vec<At> = link
            .map_or(&[][..], |link| related.of_link(link))
            .iter()
            .chain(related.followers(id))
            .copied()
            .chain(leader.and_then(|leader| self.find(leader)))
            .collect();
        mates.sort();
        mates.dedup();
        let mates = mates.into_iter().map(|at| self.at(at).id());
        mates.filter(|mate| *mate != id).collect()
    }

    fn related(&self) -> &Related {
        self.related.get_or_init(|| Related::new(&self.lanes))
    }

    /// The clips that play a media.
    pub fn clips_with<'a>(&'a self, media: &str) -> impl Iterator<Item = &'a Clip> + use<'a> {
        let clips = self.related().of_media(media).iter();
        clips.map(|at| self.at(*at))
    }

    pub fn with_mates(&self, id: &str) -> Vec<Id> {
        let mates = self.mates(id).into_iter().map(str::to_string);
        std::iter::once(id.to_string()).chain(mates).collect()
    }

    /// Why an item can't be edited, if it can't.
    pub fn lock_of(&self, at: At) -> Option<String> {
        let lane = &self.lanes[at.lane];
        if lane.is_locked() {
            return Some(locked_lane(lane));
        }
        self.at(at)
            .is_locked()
            .then(|| "That item is locked.".to_string())
    }

    pub fn gaps(&self, lane: usize) -> Vec<Gap> {
        let lane = &self.lanes[lane];
        let mut end = 0.0;
        let mut gaps = Vec::new();
        for clip in &lane.clips {
            if clip.kind == ClipKind::Captions {
                return Vec::new();
            }
            if clip.start > end {
                gaps.push(Gap {
                    track: lane.track.id.clone(),
                    next: clip.item.id.clone(),
                    from: end,
                    to: clip.start,
                });
            }
            end = f64::max(end, clip.end());
        }
        gaps
    }

    pub fn gap_at(&self, lane: usize, frame: f64) -> Option<Gap> {
        let mut gaps = self.gaps(lane).into_iter();
        gaps.find(|gap| gap.from <= frame && frame < gap.to)
    }

    pub fn gap_before(&self, track: &str, next: &str) -> Option<Gap> {
        let lane = self.lanes.iter().position(|lane| lane.id() == track)?;
        self.gaps(lane).into_iter().find(|gap| gap.next == next)
    }

    /// A copy with some clips elsewhere, for drawing a drag.
    pub fn with(&self, places: &[Place]) -> Self {
        let mut lanes = self.lanes.clone();
        let mut lifted = Vec::with_capacity(places.len());
        for place in places {
            let from = self.find(&place.id);
            lifted.extend(from.map(|at| (place, self.at(at).clone())));
        }
        for lane in &mut lanes {
            lane.clips
                .retain(|clip| !places.iter().any(|place| place.id == clip.item.id));
        }
        for (place, mut clip) in lifted {
            clip.start = place.start;
            clip.duration = place.duration;
            clip.source_in = place.source_in;
            if let Some(lane) = lanes.get_mut(place.lane) {
                let at = lane.clips.partition_point(|other| other.start < clip.start);
                lane.clips.insert(at, clip);
            }
        }
        Self {
            nested: self.nested.clone(),
            ..Self::of(self.project.clone(), lanes, self.fps)
        }
    }

    /// The item beside another, or the one on the next lane that lies nearest. Without an item it's
    /// the one of the main track under the playhead.
    pub fn neighbour(
        &self,
        id: Option<&str>,
        across: isize,
        down: isize,
        playhead: f64,
    ) -> Option<Id> {
        let nearest = |lane: usize, frame: f64| {
            let clips = self.lanes.get(lane)?.clips.iter();
            clips.min_by(|a, b| {
                let away = |clip: &Clip| (clip.start.max(frame) - clip.end().min(frame)).max(0.0);
                away(a).total_cmp(&away(b))
            })
        };
        let Some(at) = id.and_then(|id| self.find(id)) else {
            return nearest(self.main()?, playhead).map(|clip| clip.item.id.clone());
        };
        let clip = if down == 0 {
            let index = at.clip.checked_add_signed(across)?;
            self.lanes[at.lane].clips.get(index)?
        } else {
            let middle = self.at(at).start + self.at(at).duration / 2.0;
            let steps = 1..=self.lanes.len() as isize;
            let mut lanes = steps.map_while(|step| at.lane.checked_add_signed(down * step));
            lanes.find_map(|lane| nearest(lane, middle))?
        };
        Some(clip.item.id.clone())
    }

    /// Where the picture cuts, for walking from edit to edit.
    pub fn edits(&self) -> Vec<f64> {
        let mut frames: Vec<f64> = match self.main() {
            Some(main) => self.lanes[main]
                .clips
                .iter()
                .flat_map(|clip| [clip.start, clip.end()])
                .collect(),
            None => Vec::new(),
        };
        frames.extend([0.0, self.end]);
        frames.sort_by(f64::total_cmp);
        frames.dedup();
        frames
    }
}

pub fn locked_lane(lane: &Lane) -> String {
    let name = &lane.track.name;
    format!("The {name} track is locked. Unlock it to edit it.")
}

fn clips_of(track: &Track, starts: &[f64], media: &HashMap<&str, &Arc<Media>>) -> Vec<Clip> {
    let clips = track.items.iter().zip(starts).map(|(item, start)| {
        let id = item.media.as_deref();
        let media = id
            .and_then(|id| media.get(id))
            .map(|media| (*media).clone());
        Clip {
            name: name_of(item, media.as_deref()),
            kind: clip_kind(item, track),
            start: *start,
            duration: item.duration,
            source_in: item.in_frame.unwrap_or(0.0),
            item: item.clone(),
            media,
        }
    });
    let mut clips: Vec<Clip> = clips.collect();
    clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    clips
}

/// `flat`: the project without sequences, with what they play on its main track.
fn shown_by_sequences(
    lanes: &[Lane],
    flat: &Project,
    media: &HashMap<&str, &Arc<Media>>,
) -> HashMap<Id, Vec<Clip>> {
    let main = lanes.iter().find(|lane| lane.is_main());
    let clips = main.into_iter().flat_map(|lane| &lane.clips);
    let mut nested = clips
        .filter(|clip| clip.kind == ClipKind::Nested)
        .peekable();
    let track = flat.tracks.iter().find(|track| track.is_main());
    let Some(track) = track.filter(|_| nested.peek().is_some()) else {
        return HashMap::new();
    };
    let shown = clips_of(track, &main_starts(&track.items), media);
    let part = |outer: &Clip| {
        let first = shown.partition_point(|clip| clip.start < outer.start);
        let last = shown.partition_point(|clip| clip.start < outer.end());
        let clips = shown[first..last].iter().map(|clip| Clip {
            start: clip.start - outer.start,
            ..clip.clone()
        });
        (outer.item.id.clone(), clips.collect())
    };
    nested.map(part).collect()
}

fn lane_kind(track: &Track) -> LaneKind {
    match track.kind {
        _ if track.is_main() => LaneKind::Main,
        TrackKind::Video => LaneKind::Picture,
        TrackKind::Text => LaneKind::Text,
        TrackKind::Audio => LaneKind::Sound,
    }
}

fn lane_numbers(tracks: &[Arc<Track>]) -> Vec<SharedString> {
    let pictures = tracks
        .iter()
        .filter(|track| track.kind != TrackKind::Audio)
        .count();
    let (mut picture, mut sound) = (pictures, 0);
    let number = |track: &Arc<Track>| {
        if track.kind == TrackKind::Audio {
            sound += 1;
            return format!("A{sound}").into();
        }
        picture -= 1;
        format!("V{}", picture + 1).into()
    };
    tracks.iter().map(number).collect()
}

fn clip_kind(item: &Item, track: &Track) -> ClipKind {
    match item.item_type {
        ItemType::Clip => ClipKind::Video,
        ItemType::Component | ItemType::Graphic => ClipKind::Graphic,
        ItemType::Text => ClipKind::Text,
        ItemType::Captions => ClipKind::Captions,
        ItemType::Sequence => ClipKind::Nested,
        ItemType::Audio => sound_kind(item, track),
    }
}

/// The project doesn't say what a sound is. Sound that belongs to a picture is speech, the rest is
/// told by the name of its track.
fn sound_kind(item: &Item, track: &Track) -> ClipKind {
    let name = track.name.to_lowercase();
    let is_called = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if is_called(&["music", "song", "score"]) {
        ClipKind::Music
    } else if is_called(&["sfx", "effect", "foley"]) {
        ClipKind::Effect
    } else if item.link.is_some() || is_called(&["voice", "speech", "dialog", "narrat", "mic"]) {
        ClipKind::Speech
    } else {
        ClipKind::Music
    }
}

pub fn name_of(item: &Item, media: Option<&Media>) -> SharedString {
    let given = item.name.clone().filter(|name| !name.is_empty());
    let text = || {
        item.text
            .as_deref()
            .map(|text| one_line(&without_marks(text)))
    };
    let file = || media.map(|media| media.name.clone());
    let captions = || (item.item_type == ItemType::Captions).then(|| "Captions".to_owned());
    given
        .or_else(text)
        .or_else(file)
        .or_else(captions)
        .or_else(|| component_name(item.component.as_deref()?))
        .unwrap_or_else(|| item.id.clone())
        .into()
}

fn component_name(id: &str) -> Option<String> {
    let known = DRAWN_COMPONENTS.iter().find(|known| known["id"] == id)?;
    known["name"].as_str().map(str::to_owned)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::{Value, json};
    use uncut_model::JsonField;

    /// V1 holds a (0 to 100), a gap, b (120 to 180) and c (180 to 220). Text t is over a. Sounds
    /// s and u belong to a and b.
    pub fn sample() -> Board {
        board(json!([
            { "id": "titles", "kind": "text", "name": "Titles", "items": [
                { "id": "t", "type": "text", "text": "Day  four\n", "start": 10, "duration": 50 },
            ]},
            { "id": "main", "kind": "video", "name": "Footage", "role": "main", "items": [
                { "id": "a", "type": "clip", "media": "m", "in": 30, "duration": 100, "link": "l1" },
                { "id": "b", "type": "clip", "media": "m", "in": 0, "duration": 60, "gap": 20, "link": "l2" },
                { "id": "c", "type": "clip", "media": "m", "in": 5, "duration": 40,
                  "transitionIn": { "module": "transition.fade", "duration": 10 } },
            ]},
            { "id": "voice", "kind": "audio", "name": "Voice", "items": [
                { "id": "u", "type": "audio", "media": "m", "in": 0, "start": 120, "duration": 60, "link": "l2" },
                { "id": "s", "type": "audio", "media": "m", "in": 30, "start": 0, "duration": 100, "link": "l1" },
            ]},
            { "id": "music", "kind": "audio", "name": "Music", "items": [] },
        ]))
    }

    /// One clip, "a", that nothing is linked to.
    pub fn one_clip() -> Board {
        board(json!([
            { "id": "main", "kind": "video", "name": "Footage", "role": "main", "items": [
                { "id": "a", "type": "clip", "media": "m", "in": 30, "duration": 100 },
            ]},
        ]))
    }

    pub fn board(tracks: Value) -> Board {
        let project = json!({
            "format": "uncut@1", "name": "Test",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "m.mov", "path": "media/m.mov",
                        "probe": { "frames": 300, "hasAudio": true } }],
            "tracks": tracks,
        });
        let project = Project::from_value(project).unwrap();
        Board::new(&Timeline::new(&Arc::new(project)))
    }

    #[test]
    fn lanes_are_numbered_away_from_the_first_picture_and_sound() {
        let board = sample();
        let numbers: Vec<&str> = board
            .lanes
            .iter()
            .map(|lane| lane.number.as_ref())
            .collect();
        assert_eq!(numbers, ["V2", "V1", "A1", "A2"]);
    }

    #[test]
    fn clips_know_their_place_name_and_kind() {
        let board = sample();
        let b = board.clip("b").unwrap();
        assert_eq!((b.start, b.end(), b.kind), (120.0, 180.0, ClipKind::Video));
        assert_eq!(b.name, "m.mov");
        assert_eq!(board.clip("t").unwrap().name, "Day four");
        assert_eq!(board.clip("s").unwrap().kind, ClipKind::Speech);
        assert_eq!(board.end, 220.0);
        let voice: Vec<&str> = board.lanes[2].clips.iter().map(Clip::id).collect();
        assert_eq!(voice, ["s", "u"]);
    }

    #[test]
    fn links_go_both_ways() {
        let board = sample();
        assert_eq!(board.mates("a"), ["s"]);
        assert_eq!(board.mates("s"), ["a"]);
        assert!(board.mates("c").is_empty());
    }

    #[test]
    fn a_gap_is_found_by_a_frame_inside_it() {
        let board = sample();
        let gap = board.gap_at(1, 110.0).unwrap();
        assert_eq!((gap.next.as_str(), gap.from, gap.to), ("b", 100.0, 120.0));
        assert_eq!(board.gap_at(1, 120.0), None);
        assert_eq!(board.gap_before("main", "b"), Some(gap));
    }

    #[test]
    fn only_clips_in_sight_are_looked_at() {
        let board = sample();
        let seen = |from, to| -> Vec<String> {
            let clips = board.lanes[1].between(from, to).iter();
            clips.map(|clip| clip.item.id.clone()).collect()
        };
        assert_eq!(seen(0.0, 500.0), ["a", "b", "c"]);
        assert_eq!(seen(100.0, 120.0), Vec::<String>::new());
        assert_eq!(seen(99.0, 121.0), ["a", "b"]);
        assert_eq!(seen(200.0, 201.0), ["c"]);
    }

    #[test]
    fn a_drag_draws_a_changed_copy() {
        let board = sample();
        let moved = board.with(&[Place {
            id: "s".into(),
            lane: 3,
            start: 300.0,
            duration: 90.0,
            source_in: 40.0,
        }]);
        assert_eq!(moved.find("s"), Some(At { lane: 3, clip: 0 }));
        assert_eq!(moved.end, 390.0);
        assert_eq!(board.clip("s").unwrap().start, 0.0);
    }

    #[test]
    fn edits_are_the_cuts_of_the_main_track() {
        assert_eq!(sample().edits(), [0.0, 100.0, 120.0, 180.0, 220.0]);
    }
}

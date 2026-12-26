//! Copies of items at another place: paste, duplicate and a drag that copies.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use uncut_model::{
    Id, InsertItem, Item, ItemType, JsonField as _, Object, Op, TrackKind, timeline::fits_track,
};

use super::super::board::{Board, Clip, Lane, LaneKind};
use super::shift::track_op;
use super::{Ghost, Plan, Planned, base_of, free_id, free_lane_name, home_kind};

/// An item as it was when it was copied.
#[derive(Clone, Debug)]
pub struct Copied {
    item: Arc<Item>,
    name: String,
    lane: Id,
    kind: TrackKind,
    was_on_main: bool,
    /// Frames after the first of the copied items.
    offset: f64,
}

impl Copied {
    pub fn media(&self) -> Option<&str> {
        self.item.media.as_deref()
    }
}

pub fn copy(board: &Board, ids: &[Id]) -> Vec<Copied> {
    let places = ids.iter().filter_map(|id| board.find(id));
    let mut places: Vec<_> = places
        .filter(|at| board.at(*at).item.item_type != ItemType::Captions)
        .collect();
    places.sort_by(|a, b| board.at(*a).start.total_cmp(&board.at(*b).start));
    let first = places.first().map_or(0.0, |at| board.at(*at).start);
    let copied = places.into_iter().map(|at| {
        let (lane, clip) = (&board.lanes[at.lane], board.at(at));
        Copied {
            item: clip.item.clone(),
            name: clip.name.to_string(),
            lane: lane.track.id.clone(),
            kind: match lane.is_main() {
                true => home_kind(clip.item.item_type),
                false => lane.track.kind,
            },
            was_on_main: lane.is_main(),
            offset: clip.start - first,
        }
    });
    copied.collect()
}

/// Copies right after the items themselves.
pub fn duplicate(board: &Board, ids: &[Id]) -> Planned {
    let copied = copy(board, ids);
    let ends = ids.iter().filter_map(|id| board.clip(id)).map(Clip::end);
    match copied.is_empty() {
        true => Err("Select something first.".into()),
        false => paste(board, &copied, ends.fold(0.0, f64::max)),
    }
}

/// Items go to their own track while it is free there, else to another of its kind, else to a new
/// one. A clip of the main track goes in after the clip under the frame and the rest moves along.
/// Items copied together with those they are linked to are linked to each other.
pub fn paste(board: &Board, copied: &[Copied], frame: f64) -> Planned {
    if copied.is_empty() {
        return Err("Copy something first.".into());
    }
    let mut paste = Paste::new(board, copied, frame.round().max(0.0));
    for one in copied {
        paste.put(one);
    }
    let summary = match copied {
        [one] => format!("Paste {}", one.name),
        _ => format!("Paste {} items", copied.len()),
    };
    Ok(Plan {
        ops: paste.ops,
        summary,
        ghosts: paste.ghosts,
        select: paste.ids,
        ..Plan::default()
    })
}

/// A track while the copies go in.
struct Row<'a> {
    id: Id,
    kind: TrackKind,
    name: String,
    lane: Option<&'a Lane>,
    claimed: Vec<(f64, f64)>,
    takes_speech: bool,
}

struct Paste<'a> {
    board: &'a Board,
    copied: &'a [Copied],
    at: f64,
    rows: Vec<Row<'a>>,
    links: HashMap<&'a str, String>,
    groups: HashMap<&'a str, String>,
    main: Option<MainSpot>,
    /// Where items stand once the later clips of the main track have moved along.
    settled: HashMap<&'a str, f64>,
    ops: Vec<Op>,
    ghosts: Vec<Ghost>,
    ids: Vec<Id>,
    taken: Vec<Id>,
}

/// Where the next copy goes on the main track.
struct MainSpot {
    lane: usize,
    index: usize,
    start: f64,
    /// By the link of the original: how far from the wanted frame its picture lands.
    shifts: HashMap<String, f64>,
}

impl<'a> Paste<'a> {
    fn new(board: &'a Board, copied: &'a [Copied], at: f64) -> Self {
        let main = main_spot(board, copied, at);
        let rows = board.lanes.iter().map(|lane| Row {
            id: lane.track.id.clone(),
            kind: lane.track.kind,
            name: lane.track.name.clone(),
            lane: Some(lane),
            claimed: Vec::new(),
            takes_speech: holds_speech(board, lane),
        });
        Self {
            board,
            copied,
            at,
            rows: rows.collect(),
            links: shared_links(board, copied),
            groups: HashMap::new(),
            settled: settled_starts(board, copied, main.as_ref()),
            main,
            ops: Vec::new(),
            ghosts: Vec::new(),
            ids: Vec::new(),
            taken: Vec::new(),
        }
    }

    fn put(&mut self, one: &'a Copied) {
        let id = free_id(self.board, base_of(&one.item.id), &self.taken);
        self.taken.push(id.clone());
        self.ids.push(id.clone());
        let mut item = self.fresh(one, &id);
        let duration = one.item.duration;
        if let Some(main) = self.main.as_mut().filter(|_| goes_on_main(self.board, one)) {
            self.ghosts.push(Ghost {
                lane: main.lane,
                is_new: false,
                start: main.start,
                duration,
                name: one.name.clone(),
            });
            let track = self.board.lanes[main.lane].track.id.clone();
            let mut op = InsertItem::new(track, item);
            op.index = Some(main.index as f64);
            main.index += 1;
            main.start += duration;
            self.ops.push(op.into());
            return;
        }
        let link = one.item.link.as_deref();
        let shift = self
            .main
            .as_ref()
            .and_then(|main| main.shifts.get(link?).copied());
        let start = (self.at + one.offset + shift.unwrap_or(0.0)).max(0.0);
        let row = match self.row_for(one, start) {
            Some(row) => row,
            None => self.add_row(one.kind),
        };
        let is_speech = self.is_speech(one);
        let target = &mut self.rows[row];
        target.claimed.push((start, start + duration));
        target.takes_speech |= is_speech;
        self.ghosts.push(Ghost {
            lane: row,
            is_new: target.lane.is_none(),
            start,
            duration,
            name: one.name.clone(),
        });
        item.insert("start".to_string(), Value::from(start as u64));
        self.ops
            .push(InsertItem::new(target.id.clone(), item).into());
    }

    /// The fields of a copy. The transition stays with the cut it sat on.
    fn fresh(&mut self, one: &'a Copied, id: &str) -> Object {
        let Value::Object(mut item) = one.item.to_value() else {
            return Object::new();
        };
        for left_behind in ["transitionIn", "start", "gap", "linkedTo"] {
            item.shift_remove(left_behind);
        }
        item.insert("id".to_string(), id.into());
        let link = one.item.link.as_deref();
        match link.and_then(|link| self.links.get(link)) {
            Some(link) => item.insert("link".to_string(), link.clone().into()),
            None => item.shift_remove("link"),
        };
        if let Some(group) = one.item.group.as_deref() {
            let new = self.groups.entry(group);
            let new = new.or_insert_with(|| format!("group-{id}")).clone();
            item.insert("group".to_string(), new.into());
        }
        item
    }

    /// The sound of a clip that is copied with it.
    fn is_speech(&self, one: &Copied) -> bool {
        let is_its_picture = |other: &Copied| {
            other.item.item_type == ItemType::Clip
                && other.item.link == one.item.link
                && other.item.media == one.item.media
        };
        one.item.item_type == ItemType::Audio
            && one.item.link.is_some()
            && self.copied.iter().any(is_its_picture)
    }

    fn row_for(&self, one: &Copied, start: f64) -> Option<usize> {
        let end = start + one.item.duration;
        let usable = |row: &Row| self.takes(row, one, start, end);
        let own = self.rows.iter().position(|row| row.id == one.lane);
        if let Some(own) = own.filter(|own| usable(&self.rows[*own])) {
            return Some(own);
        }
        if !self.is_speech(one) {
            return self.rows.iter().position(usable);
        }
        let joins = self
            .rows
            .iter()
            .position(|row| row.takes_speech && usable(row));
        joins.or_else(|| {
            let is_plain = |row: &Row| is_plain_and_empty(row) && usable(row);
            self.rows.iter().position(is_plain)
        })
    }

    fn takes(&self, row: &Row, one: &Copied, start: f64, end: f64) -> bool {
        let is_free = |(from, to): (f64, f64)| end <= from || to <= start;
        if !row.claimed.iter().all(|claim| is_free(*claim)) {
            return false;
        }
        let Some(lane) = row.lane else {
            return row.kind == one.kind;
        };
        let fits =
            !lane.is_main() && !lane.is_locked() && fits_track(one.item.item_type, &lane.track);
        fits && lane.clips.iter().all(|clip| {
            let from = self.settled.get(clip.id()).copied().unwrap_or(clip.start);
            is_free((from, from + clip.duration))
        })
    }

    fn add_row(&mut self, kind: TrackKind) -> usize {
        let base = match kind {
            TrackKind::Audio => "audio-track",
            TrackKind::Text => "text-track",
            TrackKind::Video => "video-track",
        };
        let id = free_id(self.board, base, &self.taken);
        self.taken.push(id.clone());
        let name = self.free_name(kind);
        let main = self
            .rows
            .iter()
            .position(|row| row.lane.is_some_and(Lane::is_main));
        let index = match kind {
            TrackKind::Text => 0,
            TrackKind::Video => main.unwrap_or(0),
            TrackKind::Audio => self.rows.len(),
        };
        let fields = Object::from_iter([
            ("id".to_string(), id.clone().into()),
            ("kind".to_string(), kind.as_str().into()),
            ("name".to_string(), name.clone().into()),
        ]);
        self.ops.push(track_op(fields, index));
        for ghost in self.ghosts.iter_mut().filter(|ghost| ghost.lane >= index) {
            ghost.lane += 1;
        }
        self.rows.insert(
            index,
            Row {
                id,
                kind,
                name,
                lane: None,
                claimed: Vec::new(),
                takes_speech: false,
            },
        );
        index
    }

    fn free_name(&self, kind: TrackKind) -> String {
        let base = match kind {
            TrackKind::Audio => "Audio",
            TrackKind::Text => "Text",
            TrackKind::Video => "Video",
        };
        let name = free_lane_name(self.board, base);
        let is_new = |name: &str| self.rows.iter().all(|row| row.name != name);
        if is_new(&name) {
            return name;
        }
        let mut names = (2..).map(|n| format!("{base} {n}"));
        names.find(|name| is_new(name)).unwrap_or(name)
    }
}

fn goes_on_main(board: &Board, one: &Copied) -> bool {
    let main = board.main().map(|main| &board.lanes[main]);
    one.was_on_main
        && main.is_some_and(|main| !main.is_locked() && fits_track(one.item.item_type, &main.track))
}

fn main_spot(board: &Board, copied: &[Copied], at: f64) -> Option<MainSpot> {
    let lane = board.main()?;
    let clips = &board.lanes[lane].clips;
    let index = clips.partition_point(|clip| clip.start < at);
    let start = index
        .checked_sub(1)
        .map_or(0.0, |before| clips[before].end());
    let (mut landing, mut shifts) = (start, HashMap::new());
    for one in copied.iter().filter(|one| goes_on_main(board, one)) {
        if let Some(link) = &one.item.link {
            shifts.insert(link.clone(), landing - (at + one.offset));
        }
        landing += one.item.duration;
    }
    Some(MainSpot {
        lane,
        index,
        start,
        shifts,
    })
}

fn settled_starts<'a>(
    board: &'a Board,
    copied: &[Copied],
    main: Option<&MainSpot>,
) -> HashMap<&'a str, f64> {
    let mut settled = HashMap::new();
    let Some(main) = main else { return settled };
    let on_main = copied.iter().filter(|one| goes_on_main(board, one));
    let pushed: f64 = on_main.map(|one| one.item.duration).sum();
    if pushed == 0.0 {
        return settled;
    }
    for later in &board.lanes[main.lane].clips[main.index..] {
        for mate in board.mates(later.id()) {
            if let Some(clip) = board.clip(mate) {
                settled.insert(clip.id(), clip.start + pushed);
            }
        }
    }
    settled
}

/// A new link for each one that several of the copies share.
fn shared_links<'a>(board: &Board, copied: &'a [Copied]) -> HashMap<&'a str, String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for link in copied.iter().filter_map(|one| one.item.link.as_deref()) {
        *counts.entry(link).or_default() += 1;
    }
    let mut shared: Vec<&str> = counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(link, _)| link)
        .collect();
    shared.sort_unstable();
    let in_use = |name: &str| {
        let mut clips = board.clips();
        clips.any(|(_, clip)| clip.item.link.as_deref() == Some(name))
    };
    let mut names = (1..)
        .map(|n| format!("link-{n}"))
        .filter(|name| !in_use(name));
    let named = shared
        .into_iter()
        .filter_map(|link| Some((link, names.next()?)));
    named.collect()
}

/// A track with sounds of clips, so that copies of such sounds stay off the music's.
fn holds_speech(board: &Board, lane: &Lane) -> bool {
    let is_of_a_clip = |clip: &Clip| {
        let mates = board.mates(clip.id());
        let mut mates = mates.into_iter().filter_map(|mate| board.clip(mate));
        mates
            .any(|mate| mate.item.item_type == ItemType::Clip && mate.item.media == clip.item.media)
    };
    lane.kind == LaneKind::Sound && lane.clips.first().is_some_and(is_of_a_clip)
}

fn is_plain_and_empty(row: &Row) -> bool {
    let rest = row.name.strip_prefix("Audio").map(str::trim_start);
    let is_plain = rest.is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()));
    is_plain && row.claimed.is_empty() && row.lane.is_none_or(|lane| lane.clips.is_empty())
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;

    fn pasted(ids: &[&str], frame: f64) -> (Plan, Value) {
        let board = sample();
        let ids: Vec<Id> = ids.iter().map(|id| id.to_string()).collect();
        let plan = paste(&board, &copy(&board, &ids), frame).unwrap();
        let sent = sent(&plan);
        (plan, sent)
    }

    #[test]
    fn a_text_lands_on_its_own_track_at_the_frame() {
        let (plan, ops) = pasted(&["t"], 90.0);
        assert_eq!(ops[0]["track"], "titles");
        assert_eq!(ops[0]["item"]["start"], 90);
        assert_eq!(ops[0]["item"]["id"], "t-1");
        assert_eq!(plan.select, ["t-1"]);
        assert_eq!((plan.ghosts[0].lane, plan.ghosts[0].start), (0, 90.0));
    }

    #[test]
    fn a_text_without_room_gets_a_new_track_on_top() {
        let (plan, ops) = pasted(&["t"], 20.0);
        assert_eq!(ops[0]["op"], "add_track");
        assert_eq!(ops[0]["index"], 0);
        assert_eq!(ops[1]["track"], ops[0]["track"]["id"]);
        assert!(plan.ghosts[0].is_new);
    }

    #[test]
    fn a_linked_pair_keeps_together_under_a_new_link() {
        let (plan, ops) = pasted(&["a", "s"], 130.0);
        assert_eq!(ops[0]["track"], "main");
        assert_eq!(ops[0]["index"], 2);
        assert_eq!(ops[1]["track"], "voice");
        assert_eq!(ops[1]["item"]["start"], 180);
        assert_eq!(ops[0]["item"]["link"], ops[1]["item"]["link"]);
        assert_eq!(ops[0]["item"]["link"], "link-1");
        assert_eq!(plan.ghosts[0].start, 180.0);
    }

    #[test]
    fn a_half_of_a_pair_loses_its_link() {
        let (_, ops) = pasted(&["s"], 300.0);
        assert!(ops[0]["item"].get("link").is_none());
    }

    #[test]
    fn a_duplicate_comes_right_after_the_original() {
        let board = sample();
        let plan = duplicate(&board, &["a".into(), "s".into()]).unwrap();
        let ops = sent(&plan);
        assert_eq!(ops[0]["index"], 1);
        assert_eq!(ops[1]["item"]["start"], 100);
        assert!(duplicate(&board, &[]).is_err());
    }
}

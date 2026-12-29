//! Sequences played out: a timeline without sequence items that shows and sounds the same.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::json;
use uncut_model::sequence_timeline;
use uncut_model::timeline::{gap_of, resolve_starts};
use uncut_model::{Frame, Id, Item, ItemType, JsonField, Project, Track};

use crate::edit::{EditError, FrameRange, try_slice};
use crate::source::media_of;

/// Stands between the id of a sequence item and that of an item it plays.
pub(crate) const NESTED: &str = "--";

/// The project with every sequence item replaced by what it plays: its main items on Main, its other
/// tracks beside Main. The ids of all these begin with the item's. The same project without sequences.
/// Refused only when ids repeat, as they do in no valid project.
pub fn flatten_sequences(project: &Arc<Project>) -> Result<Arc<Project>, EditError> {
    if project.sequences.is_none() {
        return Ok(Arc::clone(project));
    }
    flattened(project, &mut Vec::new()).map(Arc::new)
}

/// `through` has the sequences that are being played already: one never plays itself.
fn flattened(project: &Project, through: &mut Vec<Id>) -> Result<Project, EditError> {
    let mut flat = Project {
        sequences: None,
        ..project.clone()
    };
    let Some(main) = project.main_track() else {
        return Ok(flat);
    };
    if !main.items.iter().any(|item| is_sequence(item)) {
        return Ok(flat);
    }
    let mut played = Played::default();
    let starts = resolve_starts(&project.tracks);
    for item in &main.items {
        if is_sequence(item) {
            let part = played_part(project, item, through)?;
            played.add_sequence(project, item, starts[item.id.as_str()], part.as_ref());
        } else {
            played.add(item);
        }
    }
    let tracks = project.tracks.iter();
    flat.tracks = tracks.flat_map(|track| played.instead_of(track)).collect();
    Ok(flat)
}

fn is_sequence(item: &Item) -> bool {
    item.item_type == ItemType::Sequence
}

/// The frames of its sequence an item plays, as a project of their own that begins at 0.
fn played_part(
    project: &Project,
    item: &Item,
    through: &mut Vec<Id>,
) -> Result<Option<Project>, EditError> {
    let id = item.sequence.as_deref();
    let sequence = id.and_then(|id| project.sequence(id));
    let Some(sequence) = sequence.filter(|sequence| !through.contains(&sequence.id)) else {
        return Ok(None);
    };
    through.push(sequence.id.clone());
    let timeline = flattened(&sequence_timeline(project, sequence), through);
    through.pop();
    let from = item.in_frame.unwrap_or(0.0);
    let range = FrameRange {
        from,
        to: from + item.duration,
    };
    Ok(try_slice(&timeline?, range)?.ok())
}

/// What Main and the tracks beside it play, item by item.
#[derive(Default)]
struct Played {
    items: Vec<Arc<Item>>,
    above: Vec<Arc<Track>>,
    below: Vec<Arc<Track>>,
    /// Beside Main, by the track that they came from.
    at_home: HashMap<Id, Vec<Arc<Item>>>,
    /// Empty frames before the next item, beside its own gap.
    owed: Frame,
}

impl Played {
    /// Every main track is replaced: a project that isn't valid may have two.
    fn instead_of(&self, track: &Arc<Track>) -> Vec<Arc<Track>> {
        if !track.is_main() {
            let mut track = Arc::clone(track);
            if let Some(items) = self.at_home.get(&track.id) {
                Arc::make_mut(&mut track).items.extend_from_slice(items);
            }
            return vec![track];
        }
        let main = Track {
            items: self.items.clone(),
            ..Track::clone(track)
        };
        let above = self.above.iter().cloned();
        let below = self.below.iter().cloned();
        above.chain([Arc::new(main)]).chain(below).collect()
    }

    fn add(&mut self, item: &Arc<Item>) {
        let mut item = Arc::clone(item);
        let gap = gap_of(&item) + std::mem::take(&mut self.owed);
        if gap > gap_of(&item) {
            Arc::make_mut(&mut item).gap = Some(gap);
        }
        self.items.push(item);
    }

    fn add_sequence(
        &mut self,
        project: &Project,
        item: &Item,
        start: Frame,
        part: Option<&Project>,
    ) {
        self.owed += gap_of(item);
        let tracks = part.map_or(&[][..], |part| &part.tracks);
        let main = tracks.iter().position(|track| track.is_main());
        let mut end = 0.0;
        if let Some(main) = main {
            let starts = resolve_starts(tracks);
            for child in &tracks[main].items {
                let start = starts[child.id.as_str()];
                let gap = start - end + std::mem::take(&mut self.owed);
                let mut child = with_inner_ids(child, &item.id);
                child.gap = (gap != 0.0).then_some(gap);
                end = start + child.duration;
                self.items.push(Arc::new(child));
            }
        }
        self.owed += item.duration - end;
        for (index, track) in tracks.iter().enumerate() {
            if track.is_main() {
                continue;
            }
            let mut track = beside_main(track, &item.id, start);
            let home = project.tracks.iter().find(|home| {
                Some(&home.id) == track.home.as_ref() && !home.is_main() && home.kind == track.kind
            });
            if let Some(home) = home.filter(|_| is_as_at_home(&track)) {
                if has_room(home, &track.items) {
                    let items = self.at_home.entry(home.id.clone()).or_default();
                    items.append(&mut track.items);
                    continue;
                }
                track.mixer = home.mixer.clone();
                track.hidden = home.hidden;
            }
            let track = Arc::new(track);
            if main.is_some_and(|main| index < main) {
                self.above.push(track);
            } else {
                self.below.push(track);
            }
        }
    }
}

/// Whether nothing on a track of a sequence stands against the level, the effects and the look of
/// the one that it came from.
pub(crate) fn is_as_at_home(track: &Track) -> bool {
    track.mixer.is_none() && track.hidden != Some(true)
}

/// Whether a track is empty where these items play.
pub(crate) fn has_room(track: &Track, items: &[Arc<Item>]) -> bool {
    let range = |item: &Item| {
        let start = item.start.unwrap_or(0.0);
        (start, start + item.duration)
    };
    items.iter().map(|item| range(item)).all(|(from, to)| {
        let mut taken = track.items.iter().map(|item| range(item));
        !taken.any(|(start, end)| from < end && start < to)
    })
}

fn beside_main(track: &Track, owner: &str, start: Frame) -> Track {
    let items = track.items.iter().map(|item| {
        let mut item = with_inner_ids(item, owner);
        item.start = Some(item.start.unwrap_or(0.0) + start);
        Arc::new(item)
    });
    Track {
        id: inner_id(owner, &track.id),
        items: items.collect(),
        ..track.clone()
    }
}

fn inner_id(owner: &str, id: &str) -> Id {
    format!("{owner}{NESTED}{id}")
}

fn with_inner_ids(item: &Item, owner: &str) -> Item {
    let inner = |id: &Option<Id>| {
        let id = id.as_deref()?;
        Some(if id.is_empty() {
            id.to_owned()
        } else {
            inner_id(owner, id)
        })
    };
    Item {
        id: inner_id(owner, &item.id),
        linked_to: inner(&item.linked_to),
        link: inner(&item.link),
        group: inner(&item.group),
        ..item.clone()
    }
}

/// What a sequence item plays through every level, with the files of its clips, to compare two
/// versions of it. None when it plays nothing.
pub(crate) fn sequence_content(
    project: &Project,
    item: &Item,
) -> Result<Option<String>, EditError> {
    let Some(part) = played_part(project, item, &mut Vec::new())? else {
        return Ok(None);
    };
    let file_of = |item: &Arc<Item>| {
        let media = media_of(project, item);
        media.map_or(Value::Null, |media| Value::from(media.path.as_str()))
    };
    let tracks = part.tracks.iter().map(|track| {
        let files = track.items.iter().map(file_of).collect();
        Value::Array(vec![track.to_value(), files])
    });
    Ok(Some(json::stringify(&tracks.collect())))
}

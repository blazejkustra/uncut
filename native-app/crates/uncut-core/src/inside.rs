//! The timeline of a sequence as a film of its own, and what is edited in it as an edit of the film.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::Value;
use uncut_model::timeline::project_duration;
use uncut_model::{
    EditSequence, Frame, Id, Item, Op, Project, Sequence, Track, TrackKind, sequence_timeline,
};

use crate::arrange::{all_items, try_ops, try_with_links, with_links};
use crate::edit::{ended_at, fields_ending_at};

const OF_THE_FILM: &str = "That belongs to the whole film. Go back to it first.";
const EMPTY: &str = "That would leave nothing in the sequence. To delete it, go back to the film.";
const IN_ITSELF: &str = "A sequence can't play itself. Put this in the film instead.";
/// Fields of the project that count the film's frames or change every clip of it.
const FILM_FIELDS: [&str; 5] = ["canvas", "markers", "scenes", "sections", "reviewNotes"];

/// An opened sequence, and the item of the timeline around it that plays it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub item: Id,
    pub sequence: Id,
}

/// The timeline of a sequence as a film of its own. The film's timeline stands among its sequences
/// in place of the opened one: a new id has to be free there too.
pub fn inner_film(project: &Project, sequence: &Sequence) -> Project {
    let mut inner = Project {
        review_notes: None,
        ..sequence_timeline(project, sequence)
    };
    let sequences = inner.sequences.iter_mut().flatten();
    for opened in sequences.filter(|other| other.id == sequence.id) {
        let opened = Arc::make_mut(opened);
        opened.tracks.clone_from(&project.tracks);
        opened.tracks.extend(tracks_for_scene_ids(project));
    }
    inner
}

/// One edit of a film and of its sequences, planned timeline by timeline. Each is planned on the
/// film as the ones before it leave it, so that no new id is made twice.
pub(crate) struct Levels {
    film: Arc<Project>,
    ops: Vec<Op>,
}

impl Levels {
    pub fn new(film: &Arc<Project>) -> Self {
        Self {
            film: Arc::clone(film),
            ops: Vec::new(),
        }
    }

    /// The film's own timeline, or that of a sequence.
    pub fn timeline(&self, sequence: Option<&str>) -> Option<Arc<Project>> {
        match sequence {
            Some(id) => Some(Arc::new(inner_film(&self.film, self.film.sequence(id)?))),
            None => Some(Arc::clone(&self.film)),
        }
    }

    /// Adds what is planned for one timeline. The edit stays as it is when that can't be made.
    pub fn add(&mut self, sequence: Option<&str>, ops: Vec<Op>) -> Result<(), String> {
        if ops.is_empty() {
            return Ok(());
        }
        let (after, ops) = match sequence {
            Some(id) => {
                let timeline = self.timeline(sequence).ok_or(OF_THE_FILM)?;
                let ops = with_links(&timeline, &ops)?;
                try_ops(&timeline, &ops)?;
                let ops = vec![EditSequence::new(id.to_owned(), ops).into()];
                (try_ops(&self.film, &ops)?, ops)
            }
            None => (try_with_links(&self.film, &ops)??, ops),
        };
        if let Some(id) = id_used_twice(&after) {
            return Err(format!("id \"{id}\" is used more than once"));
        }
        self.film = after;
        self.ops.extend(ops);
        Ok(())
    }

    pub fn into_ops(self) -> Vec<Op> {
        self.ops
    }
}

fn id_used_twice(film: &Project) -> Option<&Id> {
    let mut seen = HashSet::new();
    let mut ids = all_items(film).map(|item| &item.id);
    ids.find(|id| !seen.insert(*id))
}

/// Empty tracks with the ids of the scenes, as a sequence has none itself.
fn tracks_for_scene_ids(project: &Project) -> impl Iterator<Item = Arc<Track>> {
    let scenes = project.scenes.iter().flatten();
    scenes.map(|scene| {
        let (id, name) = (scene.id.clone(), scene.name.clone());
        Arc::new(Track::new(id, TrackKind::Text, name, Vec::new()))
    })
}

/// The opened sequences that are still there, each with an item that plays it.
pub fn still_there(project: &Project, levels: &[Opened]) -> usize {
    let mut around = Arc::new(project.clone());
    for (depth, level) in levels.iter().enumerate() {
        let plays = item_of(&around, &level.item)
            .is_some_and(|item| item.sequence.as_ref() == Some(&level.sequence));
        let sequence = project.sequence(&level.sequence).filter(|_| plays);
        let Some(sequence) = sequence else {
            return depth;
        };
        around = Arc::new(inner_film(project, sequence));
    }
    levels.len()
}

fn item_of<'a>(project: &'a Project, id: &str) -> Option<&'a Arc<Item>> {
    let mut items = project.tracks.iter().flat_map(|track| &track.items);
    items.find(|item| item.id == id)
}

/// The edit of the film that makes an edit of the innermost sequence. The items that play the
/// sequences get as long as what they play.
pub fn in_film(
    film: &Project,
    levels: &[Opened],
    ops: &[Op],
    after: &Project,
) -> Result<Vec<Op>, String> {
    let Some(level) = levels.last() else {
        return Ok(ops.to_vec());
    };
    if ops.iter().any(is_of_the_film) {
        return Err(OF_THE_FILM.to_owned());
    }
    if ops.iter().any(|op| plays_itself(film, level, op)) {
        return Err(IN_ITSELF.to_owned());
    }
    let length = project_duration(&after.tracks);
    if length == 0.0 {
        return Err(EMPTY.to_owned());
    }
    let sequence = film.sequence(&level.sequence).ok_or(OF_THE_FILM)?;
    let own = Arc::new(inner_film(film, sequence));
    let ops = with_links(&own, ops)?;
    let mut all = Vec::new();
    let mut inside = Vec::new();
    for op in ops {
        if is_inside(&op) {
            inside.push(op);
            continue;
        }
        all.extend(edit_of(level, std::mem::take(&mut inside)));
        match op {
            Op::EditSequence(around) if around.sequence == level.sequence => all.extend(around.ops),
            op => all.push(op),
        }
    }
    all.extend(edit_of(level, inside));
    all.extend(lengths(film, levels, length));
    Ok(all)
}

/// Whether an op puts an item in the opened sequence that plays this very sequence, or one that has
/// it inside.
fn plays_itself(film: &Project, opened: &Opened, op: &Op) -> bool {
    let Op::InsertItem(op) = op else {
        return false;
    };
    let played = op.item.get("sequence").and_then(Value::as_str);
    played.is_some_and(|played| plays(film, played, &opened.sequence))
}

fn plays(film: &Project, sequence: &str, wanted: &str) -> bool {
    let tracks = film.sequence(sequence).map(|sequence| &sequence.tracks);
    let items = tracks.into_iter().flatten().flat_map(|track| &track.items);
    let mut inner = items.filter_map(|item| item.sequence.as_deref());
    sequence == wanted || inner.any(|inner| plays(film, inner, wanted))
}

fn is_of_the_film(op: &Op) -> bool {
    match op {
        Op::UpdateProject(op) => FILM_FIELDS.iter().any(|field| op.set.contains_key(*field)),
        Op::NestItems(_) | Op::UnnestItem(_) | Op::ResolveReviewNotes(_) => true,
        _ => false,
    }
}

fn is_inside(op: &Op) -> bool {
    !matches!(
        op,
        Op::UpdateProject(_)
            | Op::AddMedia(_)
            | Op::UpdateMedia(_)
            | Op::DeleteMedia(_)
            | Op::EditSequence(_)
            | Op::DeleteSequence(_)
    )
}

fn edit_of(level: &Opened, ops: Vec<Op>) -> Option<Op> {
    (!ops.is_empty()).then(|| EditSequence::new(level.sequence.clone(), ops).into())
}

/// Makes the items that play the sequences follow the new length of the innermost one.
fn lengths(film: &Project, levels: &[Opened], length: Frame) -> Vec<Op> {
    let mut ops = Vec::new();
    let mut length = length;
    for depth in (0..levels.len()).rev() {
        let level = &levels[depth];
        let around = depth.checked_sub(1).map(|depth| &levels[depth]);
        let own = around.and_then(|around| film.sequence(&around.sequence));
        let mut tracks = own.map_or_else(|| film.tracks.clone(), |own| own.tracks.clone());
        let Some(sequence) = film.sequence(&level.sequence) else {
            break;
        };
        let items = tracks
            .iter_mut()
            .flat_map(|track| &mut Arc::make_mut(track).items);
        let Some(item) = items.into_iter().find(|item| item.id == level.item) else {
            break;
        };
        let was = project_duration(&sequence.tracks);
        let from = item.in_frame.unwrap_or(0.0);
        let plays_to_the_end = from + item.duration >= was;
        let duration = match plays_to_the_end {
            true => length - from,
            false => item.duration.min(length - from),
        };
        let duration = duration.max(1.0);
        if duration == item.duration {
            break;
        }
        let set = fields_ending_at(item, duration, film.canvas.fps).number("duration", duration);
        let change = set.update(&level.item);
        ops.push(match around {
            Some(around) => EditSequence::new(around.sequence.clone(), vec![change]).into(),
            None => change,
        });
        *item = Arc::new(ended_at(item, duration, film.canvas.fps));
        length = project_duration(&tracks);
    }
    ops
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField as _;

    use super::*;
    use crate::plan::Desk;

    /// A film of 300 frames: a clip, and a sequence that plays a clip and another sequence.
    fn film() -> Project {
        let clip =
            |id: &str| json!({ "id": id, "type": "clip", "media": "m", "in": 0, "duration": 100 });
        let plays = |id: &str, sequence: &str, duration: i64| {
            json!({ "id": id, "type": "sequence", "sequence": sequence, "duration": duration,
            "gainKeys": [{ "frame": 0, "db": 0 }, { "frame": duration, "db": -20 }] })
        };
        let track = |id: &str, items: Value| json!([{ "id": id, "kind": "video", "role": "main", "name": "Main", "items": items }]);
        let project = json!({
            "format": "uncut/0", "name": "Film",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "m", "path": "m.mp4", "probe": { "frames": 900 } }],
            "tracks": track("main", json!([clip("a"), plays("outer", "s1", 200)])),
            "sequences": [
                { "id": "s1", "name": "One", "tracks": track("s1-main", json!([clip("b"), plays("inner", "s2", 100)])) },
                { "id": "s2", "name": "Two", "tracks": track("s2-main", json!([clip("c")])) },
            ],
        });
        Project::from_value(project).unwrap()
    }

    fn opened(item: &str, sequence: &str) -> Opened {
        Opened {
            item: item.to_owned(),
            sequence: sequence.to_owned(),
        }
    }

    #[test]
    fn an_edit_of_a_sequence_changes_the_length_of_all_that_plays_it() {
        let film = film();
        let levels = [opened("outer", "s1"), opened("inner", "s2")];
        assert_eq!(still_there(&film, &levels), 2);
        assert_eq!(
            still_there(&film, &[opened("outer", "s1"), opened("gone", "s2")]),
            1
        );
        let own = Desk::new(Arc::new(inner_film(&film, film.sequence("s2").unwrap())));
        let ops = json!([{ "op": "trim_item", "item": "c", "edge": "end", "frames": 40 }]);
        let ops = Vec::<Op>::from_value(ops).unwrap();
        let after = own.draft(&ops).unwrap();
        let ops = in_film(&film, &levels, &ops, &after).unwrap();
        let after = Desk::new(Arc::new(film)).draft(&ops).unwrap();
        let inner = &after.sequence("s1").unwrap().tracks[0].items[1];
        let lengths = [inner.duration, after.tracks[0].items[1].duration];
        assert_eq!(lengths, [60.0, 160.0]);
        let level = |item: &Item| item.gain_keys.as_ref().unwrap()[1].db;
        assert_eq!(
            [level(inner), level(&after.tracks[0].items[1])],
            [-12.0, -16.0]
        );
        let marker = json!([{ "op": "update_project", "set": { "markers": [] } }]);
        let marker = Vec::<Op>::from_value(marker).unwrap();
        assert_eq!(
            in_film(&after, &levels, &marker, &after).unwrap_err(),
            OF_THE_FILM
        );
    }
}

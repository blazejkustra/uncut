//! The sequences that the window has opened: the timeline of the innermost one stands in place of
//! the film's, and what is edited in it goes to the film.

use std::sync::Arc;

use gpui::{Context, SharedString};
use serde_json::Value;
use uncut_core::Timeline;
use uncut_core::arrange::with_links;
use uncut_model::timeline::project_duration;
use uncut_model::{
    EditSequence, Frame, Id, Item, Object, Op, Project, Sequence, Track, TrackKind, UpdateItem,
    sequence_timeline,
};

use super::ahead::State;
use super::{Entered, Session};
use crate::timeline::plan::{Plan, Planned};

const OF_THE_FILM: &str = "That belongs to the whole film. Go back to it first.";
const EMPTY: &str = "That would leave nothing in the sequence. To delete it, go back to the film.";
const IN_ITSELF: &str = "A sequence can't play itself. Put this in the film instead.";
/// Fields of the project that count the film's frames or change every clip of it.
const FILM_FIELDS: [&str; 5] = ["canvas", "markers", "scenes", "sections", "reviewNotes"];

/// An opened sequence, and the item of the timeline around it that plays it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Level {
    pub item: Id,
    pub sequence: Id,
    /// Where the playhead was in the timeline around it.
    pub came_from: Frame,
}

/// The timeline of a sequence as a film of its own. The film's timeline stands among its sequences
/// in place of the opened one: a new id has to be free there too.
fn inner_film(project: &Project, sequence: &Sequence) -> Project {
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

/// Empty tracks with the ids of the scenes, as a sequence has none itself.
fn tracks_for_scene_ids(project: &Project) -> impl Iterator<Item = Arc<Track>> {
    let scenes = project.scenes.iter().flatten();
    scenes.map(|scene| {
        let (id, name) = (scene.id.clone(), scene.name.clone());
        Arc::new(Track::new(id, TrackKind::Text, name, Vec::new()))
    })
}

/// The opened sequences that are still there, each with an item that plays it.
fn still_there(project: &Project, levels: &[Level]) -> usize {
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
fn in_film(
    film: &Project,
    levels: &[Level],
    ops: &[Op],
    after: &Project,
) -> Result<Vec<Op>, String> {
    let Some(level) = levels.last() else {
        return Ok(ops.to_vec());
    };
    if ops.iter().any(is_of_the_film) {
        return Err(OF_THE_FILM.to_owned());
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
fn plays_itself(film: &Project, levels: &[Level], op: &Op) -> bool {
    let (Some(opened), Op::InsertItem(op)) = (levels.last(), op) else {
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

fn edit_of(level: &Level, ops: Vec<Op>) -> Option<Op> {
    (!ops.is_empty()).then(|| EditSequence::new(level.sequence.clone(), ops).into())
}

/// Makes the items that play the sequences follow the new length of the innermost one.
fn lengths(film: &Project, levels: &[Level], length: Frame) -> Vec<Op> {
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
        let set = Object::from_iter([("duration".to_owned(), duration.into())]);
        let change: Op = UpdateItem::new(level.item.clone(), set).into();
        ops.push(match around {
            Some(around) => EditSequence::new(around.sequence.clone(), vec![change]).into(),
            None => change,
        });
        Arc::make_mut(item).duration = duration;
        length = project_duration(&tracks);
    }
    ops
}

impl Session {
    /// Reads the opened sequence from the project as it is now, and leaves those that are gone.
    pub(super) fn look_inside(&mut self, cx: &mut Context<Self>) {
        let Some(film) = self.film().map(|film| film.board.project.clone()) else {
            return;
        };
        let left = still_there(&film, &self.levels);
        let gone = self.levels.drain(left..).next();
        let innermost = self.levels.last();
        let sequence = innermost.and_then(|level| film.sequence(&level.sequence));
        self.inside = sequence.map(|sequence| {
            let film = Arc::new(inner_film(&film, sequence));
            State::new(Timeline::new(&film))
        });
        if let Some(inside) = &self.inside {
            self.names.learn(&inside.board);
        }
        if let Some(gone) = gone {
            self.draft = None;
            cx.emit(Entered {
                frame: gone.came_from,
            });
        }
    }

    /// The names of the opened sequences, the outermost first.
    pub fn opened(&self) -> Vec<SharedString> {
        let film = self.film().map(|film| &film.board.project);
        let sequences = self.levels.iter().filter_map(|level| {
            let sequence = film?.sequence(&level.sequence)?;
            Some(SharedString::from(sequence.name.clone()))
        });
        sequences.collect()
    }

    pub fn is_inside(&self) -> bool {
        !self.levels.is_empty()
    }

    /// Shows the timeline of the sequence that an item plays. `frame`: where the playhead is.
    pub fn enter(&mut self, item: &str, frame: f64, cx: &mut Context<Self>) {
        let board = self.kept_board();
        let Some(clip) = board.as_ref().and_then(|board| board.clip(item)) else {
            return;
        };
        let Some(sequence) = clip.item.sequence.clone() else {
            return;
        };
        let local = (frame - clip.start).max(0.0).min(clip.duration - 1.0);
        let inner = local + clip.item.in_frame.unwrap_or(0.0);
        self.levels.push(Level {
            item: item.to_owned(),
            sequence,
            came_from: frame,
        });
        self.go_to_level(Vec::new(), inner, cx);
    }

    /// Goes back to the timeline around the opened sequence, with what plays it selected.
    pub fn leave(&mut self, frame: f64, cx: &mut Context<Self>) {
        let Some(level) = self.levels.pop() else {
            return;
        };
        self.look_inside(cx);
        let board = self.kept_board();
        let clip = board.as_ref().and_then(|board| board.clip(&level.item));
        let outer = clip.map_or(level.came_from, |clip| {
            let local = frame - clip.item.in_frame.unwrap_or(0.0);
            clip.start + local.max(0.0).min(clip.duration - 1.0)
        });
        self.go_to_level(vec![level.item], outer, cx);
    }

    /// Leaves every sequence for a frame of the film. False in the film already.
    pub fn back_to_film(&mut self, frame: f64, cx: &mut Context<Self>) -> bool {
        let was_inside = self.is_inside();
        if was_inside {
            self.levels.clear();
            self.go_to_level(Vec::new(), frame, cx);
        }
        was_inside
    }

    fn go_to_level(&mut self, selected: Vec<Id>, frame: f64, cx: &mut Context<Self>) {
        self.look_inside(cx);
        self.draft = None;
        self.selected = selected;
        (self.gap, self.cut) = (None, None);
        cx.emit(Entered { frame });
        cx.notify();
    }

    /// A plan made in an opened sequence as the edit of the film that does it.
    pub(super) fn for_film(&self, plan: Plan) -> Planned {
        let (Some(inside), Some(film)) = (&self.inside, self.film()) else {
            return Ok(plan);
        };
        if plan.ops.is_empty() {
            return Ok(plan);
        }
        let film = &film.board;
        let mut ops = plan.ops.iter();
        if ops.any(|op| plays_itself(&film.project, &self.levels, op)) {
            return Err(IN_ITSELF.to_owned());
        }
        let after = inside.board.desk().draft(&plan.ops)?;
        let ops = in_film(&film.project, &self.levels, &plan.ops, &after)?;
        let plan = Plan {
            ops,
            places: Vec::new(),
            ..plan
        };
        let plan = match self.overlays_follow {
            true => plan.with_overlays(film),
            false => plan,
        };
        Ok(plan.with_marks(film))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_core::plan::Desk;
    use uncut_model::JsonField as _;

    use super::*;

    /// A film of 300 frames: a clip, and a sequence that plays a clip and another sequence.
    fn film() -> Project {
        let clip =
            |id: &str| json!({ "id": id, "type": "clip", "media": "m", "in": 0, "duration": 100 });
        let plays = |id: &str, sequence: &str, duration: i64| json!({ "id": id, "type": "sequence", "sequence": sequence, "duration": duration });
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

    fn level(item: &str, sequence: &str) -> Level {
        Level {
            item: item.to_owned(),
            sequence: sequence.to_owned(),
            came_from: 0.0,
        }
    }

    #[test]
    fn an_edit_of_a_sequence_changes_the_length_of_all_that_plays_it() {
        let film = film();
        let levels = [level("outer", "s1"), level("inner", "s2")];
        assert_eq!(still_there(&film, &levels), 2);
        assert_eq!(
            still_there(&film, &[level("outer", "s1"), level("gone", "s2")]),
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
        let marker = json!([{ "op": "update_project", "set": { "markers": [] } }]);
        let marker = Vec::<Op>::from_value(marker).unwrap();
        assert_eq!(
            in_film(&after, &levels, &marker, &after).unwrap_err(),
            OF_THE_FILM
        );
    }
}

//! The patch between two projects that share most of their parts, as those before and after an
//! edit do.

use std::sync::Arc;

use serde_json::Value;
use uncut_compat::json;

use super::{Action, Change, Patch, Step, compare, compare_objects_with};
use crate::fields::JsonField;
use crate::project::{Item, Media, Project, Sequence, Track};

impl Patch {
    /// `between` for the JSON of two projects. What they share isn't looked at.
    pub fn between_projects(before: &Project, after: &Project) -> Self {
        let mut changes = Vec::new();
        before.compare_to(after, &mut Vec::new(), &mut changes);
        Self(changes)
    }
}

trait Part: JsonField {
    /// Whether their JSON is the same.
    fn is_like(&self, other: &Self) -> bool {
        json::equal(&self.to_value(), &other.to_value())
    }

    fn compare_to(&self, after: &Self, path: &mut Vec<Step>, changes: &mut Vec<Change>) {
        compare(&self.to_value(), &after.to_value(), path, changes);
    }
}

impl Part for Item {}
impl Part for Media {}

impl Part for Track {
    fn is_like(&self, other: &Self) -> bool {
        are_same(&self.items, &other.items)
            && json::equal(
                &self.without_items().to_value(),
                &other.without_items().to_value(),
            )
    }

    fn compare_to(&self, after: &Self, path: &mut Vec<Step>, changes: &mut Vec<Change>) {
        let (own, theirs) = (self.without_items(), after.without_items());
        compare_fields(&own, &theirs, path, changes, |key, path, changes| {
            let is_items = key == "items";
            if is_items {
                compare_parts(&self.items, &after.items, path, changes);
            }
            is_items
        });
    }
}

impl Part for Sequence {
    fn is_like(&self, other: &Self) -> bool {
        are_same(&self.tracks, &other.tracks)
            && json::equal(
                &without_tracks(self).to_value(),
                &without_tracks(other).to_value(),
            )
    }

    fn compare_to(&self, after: &Self, path: &mut Vec<Step>, changes: &mut Vec<Change>) {
        let (own, theirs) = (without_tracks(self), without_tracks(after));
        compare_fields(&own, &theirs, path, changes, |key, path, changes| {
            let is_tracks = key == "tracks";
            if is_tracks {
                compare_parts(&self.tracks, &after.tracks, path, changes);
            }
            is_tracks
        });
    }
}

impl Part for Project {
    fn compare_to(&self, after: &Self, path: &mut Vec<Step>, changes: &mut Vec<Change>) {
        let sequences = self.sequences.as_ref().zip(after.sequences.as_ref());
        let fields = |project: &Self| Self {
            media: Vec::new(),
            tracks: Vec::new(),
            sequences: match sequences {
                Some(_) => Some(Vec::new()),
                None => project.sequences.clone(),
            },
            ..project.clone()
        };
        let (own, theirs) = (fields(self), fields(after));
        compare_fields(&own, &theirs, path, changes, |key, path, changes| {
            match (key, sequences) {
                ("media", _) => compare_parts(&self.media, &after.media, path, changes),
                ("tracks", _) => compare_parts(&self.tracks, &after.tracks, path, changes),
                ("sequences", Some((own, theirs))) => compare_parts(own, theirs, path, changes),
                _ => return false,
            }
            true
        });
    }
}

fn without_tracks(sequence: &Sequence) -> Sequence {
    Sequence {
        tracks: Vec::new(),
        ..sequence.clone()
    }
}

fn compare_fields<T: JsonField>(
    before: &T,
    after: &T,
    path: &mut Vec<Step>,
    changes: &mut Vec<Change>,
    compares: impl FnMut(&str, &mut Vec<Step>, &mut Vec<Change>) -> bool,
) {
    if let (Value::Object(before), Value::Object(after)) = (before.to_value(), after.to_value()) {
        compare_objects_with(&before, &after, path, changes, compares);
    }
}

/// As `compare_lists` does it.
fn compare_parts<T: Part>(
    before: &[Arc<T>],
    after: &[Arc<T>],
    path: &mut Vec<Step>,
    changes: &mut Vec<Change>,
) {
    let head = before
        .iter()
        .zip(after)
        .take_while(|(a, b)| is_same(a, b))
        .count();
    let (before, after) = (&before[head..], &after[head..]);
    let tail = before
        .iter()
        .rev()
        .zip(after.iter().rev())
        .take_while(|(a, b)| is_same(a, b))
        .count();
    let before = &before[..before.len() - tail];
    let after = &after[..after.len() - tail];
    if before.len() != after.len() {
        changes.push(Change {
            path: path.clone(),
            action: Action::Splice {
                at: head,
                removed: before.len(),
                added: after.iter().map(|part| part.to_value()).collect(),
            },
        });
        return;
    }
    for (index, (before, after)) in before.iter().zip(after).enumerate() {
        if Arc::ptr_eq(before, after) {
            continue;
        }
        path.push(Step::Index(head + index));
        before.compare_to(after, path, changes);
        path.pop();
    }
}

fn is_same<T: Part>(a: &Arc<T>, b: &Arc<T>) -> bool {
    Arc::ptr_eq(a, b) || a.is_like(b)
}

fn are_same<T: Part>(a: &[Arc<T>], b: &[Arc<T>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| is_same(a, b))
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;

    use super::*;

    fn text(id: &str, start: u32) -> Value {
        json!({ "id": id, "type": "text", "start": start, "duration": 9, "text": "A \"line\"\n" })
    }

    /// A project after each of a few edits. Every one shares with the one before what stayed.
    pub fn versions() -> Vec<Arc<Project>> {
        let titles: Vec<_> = (0..6)
            .map(|index| text(&format!("t{index}"), index * 10))
            .collect();
        let first = json!({
            "format": "uncut/0", "name": "Film", "note": { "kept": [1, 2.5] },
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "m.mp4", "path": "m.mp4" }],
            "tracks": [
                { "id": "titles", "kind": "text", "name": "Titles", "items": titles },
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] },
            ],
        });
        let mut versions = vec![Arc::new(Project::from_value(first).unwrap())];
        let mut then = |change: &dyn Fn(&mut Project)| {
            let mut next = Project::clone(versions.last().unwrap());
            change(&mut next);
            versions.push(Arc::new(next));
        };
        let item = |id: &str| Arc::new(Item::from_value(text(id, 90)).unwrap());
        let nested = json!([
            { "id": "one", "name": "One", "tracks": [
                { "id": "n", "kind": "text", "name": "N", "items": [text("a", 0), text("b", 9)] },
            ] },
            { "id": "two", "name": "Two", "tracks": [] },
        ]);
        let nested = Vec::<Arc<Sequence>>::from_value(nested).unwrap();
        then(&|it| titles_of(it).items.insert(3, item("new")));
        then(&|it| Arc::make_mut(&mut titles_of(it).items[1]).duration = 30.0);
        then(&|it| titles_of(it).items.swap(0, 5));
        then(&|it| titles_of(it).items.truncate(2));
        then(&|it| titles_of(it).hidden = Some(true));
        then(&|it| it.sequences = Some(nested.clone()));
        then(&|it| {
            let sequence = Arc::make_mut(&mut it.sequences.as_mut().unwrap()[0]);
            sequence.name = "Renamed".into();
            Arc::make_mut(&mut sequence.tracks[0]).items.pop();
        });
        then(&|it| drop(it.sequences.as_mut().unwrap().remove(1)));
        then(&|it| Arc::make_mut(&mut it.media[0]).name = "other.mp4".into());
        then(&|it| it.name = "Another".into());
        then(&|it| it.sequences = None);
        then(&|it| it.tracks.swap(0, 1));
        then(&|it| drop(it.tracks.pop()));
        versions
    }

    fn titles_of(project: &mut Project) -> &mut Track {
        Arc::make_mut(&mut project.tracks[0])
    }

    #[test]
    fn a_patch_between_projects_is_the_one_between_their_json() {
        let versions = versions();
        for before in &versions {
            for after in &versions {
                let (own, theirs) = (before.to_value(), after.to_value());
                let expected = Patch::between(&own, &theirs);
                assert_eq!(Patch::between_projects(before, after), expected);
                let shares_nothing = Project::from_value(own).unwrap();
                assert_eq!(Patch::between_projects(&shares_nothing, after), expected);
            }
        }
    }
}

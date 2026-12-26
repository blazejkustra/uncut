use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::{json, number};
use uncut_model::timeline::resolve_starts;
use uncut_model::{Frame, Item, ItemType, JsonField, Problem, Project, Track};

use super::EditError;
use super::draft::{DraftTrack, Halt, Part};
use crate::nesting::sequence_content;

const ASK: &str = "leave it as it is, or ask the user to unlock it";

fn problem(path: String, message: String) -> Problem {
    Problem::new("locked", path, message)
}

fn track_problem(id: &str, name: &str) -> Problem {
    problem(
        format!("/tracks/{id}"),
        format!("the track \"{name}\" is locked: {ASK}"),
    )
}

fn item_problem(track: &str, item: &str) -> Problem {
    problem(
        format!("/tracks/{track}/items/{item}"),
        format!("\"{item}\" is locked: {ASK}"),
    )
}

/// Refuses a locked track.
pub(super) fn guard_track(track: &DraftTrack) -> Result<(), Halt> {
    if !track.is_locked() {
        return Ok(());
    }
    let message = format!("Track \"{}\" is locked: unlock it to edit it", track.name());
    let problem = track_problem(track.id(), track.name());
    Err(EditError::with(message, vec![problem]).into())
}

/// Refuses a locked item, and any on a locked track.
pub(super) fn guard(track: &DraftTrack, item: &Part<Item>) -> Result<(), Halt> {
    guard_track(track)?;
    if !item.is_locked() {
        return Ok(());
    }
    let message = format!("\"{}\" is locked: unlock it to edit it", item.id());
    let problem = item_problem(track.id(), item.id());
    Err(EditError::with(message, vec![problem]).into())
}

/// What an agent's edit did to something the user locked. The ops themselves refuse a locked item:
/// this finds what they reach from beside it, such as a ripple, a relink or a transition.
pub(super) fn lock_problem(
    before: &Arc<Project>,
    after: &Arc<Project>,
) -> Result<Option<Problem>, EditError> {
    let mut tracks = before.tracks.iter().filter(|track| is_locked(track));
    if let Some(problem) = tracks.find_map(|track| changed_track(track, after)) {
        return Ok(Some(problem));
    }
    let locked = before.tracks.iter().flat_map(|track| {
        let items = track.items.iter().enumerate();
        items
            .filter(|(_, item)| is_locked(track) || item.locked == Some(true))
            .map(move |(index, _)| (track, index))
    });
    let mut locked = locked.peekable();
    if locked.peek().is_none() {
        return Ok(None);
    }
    let change = Change {
        starts_before: resolve_starts(&before.tracks),
        starts_after: resolve_starts(&after.tracks),
        before,
        after,
    };
    let mut problems = locked.map(|(track, index)| change.problem_of(track, index));
    problems.find_map(Result::transpose).transpose()
}

fn is_locked(track: &Track) -> bool {
    track.locked == Some(true)
}

fn changed_track(track: &Arc<Track>, after: &Project) -> Option<Problem> {
    let Some(now) = after.tracks.iter().find(|now| now.id == track.id) else {
        return Some(track_problem(&track.id, &track.name));
    };
    if Arc::ptr_eq(track, now) {
        return None;
    }
    if !is_locked(now) {
        let message = format!(
            "only the user can unlock the track \"{}\"; ask them to",
            track.name
        );
        return Some(problem(format!("/tracks/{}", track.id), message));
    }
    (track_fields(track) != track_fields(now)).then(|| track_problem(&track.id, &track.name))
}

fn track_fields(track: &Track) -> String {
    let fields = Track {
        items: Vec::new(),
        ..track.clone()
    };
    json::stringify(&fields.to_value())
}

/// What an item plays, as text: the order of its keys counts, as in the TypeScript app. Its place is
/// compared apart, in frames.
fn content(item: &Item) -> String {
    let content = Item {
        gap: None,
        start: None,
        locked: None,
        ..item.clone()
    };
    json::stringify(&content.to_value())
}

/// The project before and after an edit.
struct Change<'a> {
    before: &'a Arc<Project>,
    after: &'a Arc<Project>,
    starts_before: HashMap<&'a str, Frame>,
    starts_after: HashMap<&'a str, Frame>,
}

impl Change<'_> {
    /// What happened to a locked item.
    fn problem_of(&self, track: &Track, index: usize) -> Result<Option<Problem>, EditError> {
        let item = &track.items[index];
        let changed = || Ok(Some(item_problem(&track.id, &item.id)));
        let path = format!("/tracks/{}/items/{}", track.id, item.id);
        let Some((now_track, now_index)) = place_of(self.after, &item.id) else {
            return changed();
        };
        if now_track.id != track.id {
            return changed();
        }
        let now = &now_track.items[now_index];
        if item.locked == Some(true) && now.locked != Some(true) {
            let id = &item.id;
            let message = format!("only the user can unlock \"{id}\"; ask them to");
            return Ok(Some(problem(path, message)));
        }
        if !Arc::ptr_eq(item, now) && content(item) != content(now) {
            return changed();
        }
        if item.item_type == ItemType::Sequence
            && sequence_content(self.before, item)? != sequence_content(self.after, now)?
        {
            return changed();
        }
        let moved = self
            .moved(item, &path)
            .or_else(|| self.relinked(item))
            .or_else(|| {
                let was = next_transition(track, index);
                (was != next_transition(now_track, now_index)).then(|| {
                    let id = &item.id;
                    let message = format!(
                        "\"{id}\" is locked, and the transition after it plays over its end: {ASK}"
                    );
                    problem(path, message)
                })
            });
        Ok(moved)
    }

    fn moved(&self, item: &Item, path: &str) -> Option<Problem> {
        let from = self.starts_before.get(item.id.as_str())?;
        let to = self.starts_after.get(item.id.as_str())?;
        (from != to).then(|| {
            let message = format!(
                "\"{}\" is locked, and this edit would move it from frame {} to {} (a ripple before it): keep it where it is by giving the item after the cut a gap, use replace_range, or ask the user to unlock it",
                item.id,
                number::to_text(*from),
                number::to_text(*to)
            );
            problem(path.to_owned(), message)
        })
    }

    fn relinked(&self, item: &Item) -> Option<Problem> {
        let id = item.media.as_deref()?;
        let path_in = |project: &Project| {
            let media = project.media.iter().find(|media| media.id == id)?;
            Some(media.path.clone())
        };
        let path = path_in(self.before)?;
        (path_in(self.after) != Some(path)).then(|| {
            let message = format!(
                "\"{}\" is locked and plays \"{id}\": relink it only if the user unlocks the clip",
                item.id
            );
            problem(format!("/media/{id}"), message)
        })
    }
}

fn place_of<'a>(project: &'a Project, id: &str) -> Option<(&'a Track, usize)> {
    project.tracks.iter().find_map(|track| {
        let index = track.items.iter().position(|item| item.id == id)?;
        Some((&**track, index))
    })
}

/// The transition after a main item: it plays over the item's last frames.
fn next_transition(track: &Track, index: usize) -> Option<String> {
    let next = track.items.get(index + 1).filter(|_| track.is_main())?;
    let transition: Value = next.transition_in.as_ref()?.to_value();
    Some(json::stringify(&transition))
}

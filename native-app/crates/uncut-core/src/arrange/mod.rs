//! Edits planned from the timeline: linked items that go along, and gaps that keep the rest in place.

mod follow;
mod gaps;
mod make_room;
mod paced;
mod retime;
mod round;
mod spans;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::timeline::timeline_problems;
use uncut_model::{Id, Item, Op, Project, Track};

pub(crate) use self::retime::moved_keys;
pub use follow::{link_lines, with_links};
pub(crate) use follow::{named_item, refusal, solo_items, try_with_links, without_number};
pub use gaps::{Placement, gap_ops, shift_main_items};
pub(crate) use gaps::{clear_transition, keep_places, pass_on_gaps, update_item};
pub(crate) use make_room::move_away;
pub use retime::{Retiming, retime_set};
pub(crate) use round::{Taken, has_same_ramp, is_timed_alike};
pub(crate) use spans::link_set;

use crate::edit::{EditError, apply_unchecked};

/// Every id in use: of media, tracks, items, scenes and sequences.
pub fn taken_ids(project: &Project) -> HashSet<Id> {
    let sequences = project.sequences.iter().flatten();
    let nested = sequences.clone().flat_map(|sequence| &sequence.tracks);
    let ids_on = |track: &'_ Arc<Track>| -> Vec<Id> {
        let items = track.items.iter().map(|item| item.id.clone());
        items.chain([track.id.clone()]).collect()
    };
    let mut ids: HashSet<_> = project
        .tracks
        .iter()
        .chain(nested)
        .flat_map(ids_on)
        .collect();
    ids.extend(project.media.iter().map(|media| media.id.clone()));
    let scenes = project.scenes.iter().flatten();
    ids.extend(scenes.map(|scene| scene.id.clone()));
    ids.extend(sequences.map(|sequence| sequence.id.clone()));
    ids
}

/// Every item of the film and of its sequences.
pub(crate) fn all_items(project: &Project) -> impl Iterator<Item = &Item> {
    let sequences = project.sequences.iter().flatten();
    let nested = sequences.flat_map(|sequence| &sequence.tracks);
    let tracks = project.tracks.iter().chain(nested);
    tracks.flat_map(|track| &track.items).map(|item| &**item)
}

/// The name of a new group around an item, which none but `members` has.
pub(crate) fn group_around(project: &Project, item: &str, members: &[Id]) -> String {
    let others = all_items(project).filter(|item| !members.contains(&item.id));
    let mut taken: HashSet<_> = others.filter_map(|item| item.group.clone()).collect();
    let name = format!("group-{item}");
    match taken.contains(&name) {
        true => unique_id(&name, &mut taken),
        false => name,
    }
}

/// The first free id of `base-1`, `base-2` and so on, which is taken from now on.
pub fn unique_id(base: &str, taken: &mut HashSet<Id>) -> Id {
    let mut numbered = (1_u64..).map(|number| format!("{base}-{number}"));
    let id = numbered.find(|id| !taken.contains(id));
    let id = id.expect("a set in memory leaves a number free");
    taken.insert(id.clone());
    id
}

/// The project after ops of the user, held to the rules of the timeline alone, or the first thing
/// wrong with it.
pub(crate) fn try_ops(project: &Arc<Project>, ops: &[Op]) -> Result<Arc<Project>, String> {
    let first_message = |error: EditError| {
        let first = error.problems.into_iter().next();
        first.map_or(error.message, |problem| problem.message)
    };
    check_timeline(apply_unchecked(project, ops).map_err(first_message)?)
}

/// The project, or the first thing wrong with its timeline.
fn check_timeline(after: Arc<Project>) -> Result<Arc<Project>, String> {
    match timeline_problems(&after).into_iter().next() {
        Some(problem) => Err(problem.message),
        None => Ok(after),
    }
}

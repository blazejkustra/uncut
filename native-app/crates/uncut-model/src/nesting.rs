//! Sequences: timelines of the project that items on the main track play.

use std::collections::HashSet;
use std::sync::Arc;

use uncut_compat::number;

use crate::fields::JsonField;
use crate::problem::Problem;
use crate::project::{Frame, Item, ItemType, Project, Sequence, Track};
use crate::timeline::project_duration;

/// What a sequence item may have. Anything else would need the sequence's picture as one layer.
const SEQUENCE_ITEM_KEYS: [&str; 9] = [
    "id", "type", "name", "sequence", "in", "duration", "gap", "locked", "group",
];

/// A sequence's own timeline as a project with the same media and canvas.
pub fn sequence_timeline(project: &Project, sequence: &Sequence) -> Project {
    Project {
        tracks: sequence.tracks.clone(),
        scenes: None,
        markers: None,
        sections: None,
        ..project.clone()
    }
}

/// How long a sequence plays.
pub fn sequence_length(sequence: &Sequence) -> Frame {
    project_duration(&sequence.tracks)
}

/// What the timeline rules can't say about sequences. `check` validates a sequence's timeline.
pub(crate) fn sequence_problems(
    project: &Project,
    check: impl Fn(&Project) -> Vec<Problem>,
) -> Vec<Problem> {
    let mut problems = item_problems(project, &project.tracks, "");
    let mut taken: HashSet<&str> = ids(&project.tracks).collect();
    for sequence in project.sequences.iter().flatten() {
        let path = format!("/sequences/{}", sequence.id);
        if plays_itself(project, &sequence.id, &mut Vec::new()) {
            let id = &sequence.id;
            let message = format!("\"{id}\" plays itself through a sequence item");
            problems.push(Problem::new("sequence-cycle", path, message));
            continue;
        }
        for id in ids(&sequence.tracks) {
            if !taken.insert(id) {
                let message = format!("id \"{id}\" is used more than once");
                problems.push(Problem::new("duplicate-id", &path, message));
            }
        }
        for problem in check(&sequence_timeline(project, sequence)) {
            problems.push(Problem {
                path: format!("{path}{}", problem.path),
                ..problem
            });
        }
        problems.extend(item_problems(project, &sequence.tracks, &path));
    }
    problems
}

/// The ids of tracks, each followed by those of its items.
fn ids(tracks: &[Arc<Track>]) -> impl Iterator<Item = &str> {
    tracks.iter().flat_map(|track| {
        let items = track.items.iter().map(|item| item.id.as_str());
        std::iter::once(track.id.as_str()).chain(items)
    })
}

fn plays_itself<'a>(project: &'a Project, id: &'a str, through: &mut Vec<&'a str>) -> bool {
    if through.contains(&id) {
        return true;
    }
    let Some(sequence) = project.sequence(id) else {
        return false;
    };
    through.push(id);
    let found = sequence
        .tracks
        .iter()
        .flat_map(|track| &track.items)
        .filter(|item| item.item_type == ItemType::Sequence)
        .filter_map(|item| item.sequence.as_deref())
        .any(|played| plays_itself(project, played, through));
    through.pop();
    found
}

fn item_problems(project: &Project, tracks: &[Arc<Track>], path: &str) -> Vec<Problem> {
    let mut problems = Vec::new();
    for track in tracks.iter().filter(|track| track.is_main()) {
        for (index, item) in track.items.iter().enumerate() {
            if item.item_type == ItemType::Sequence {
                let path = format!("{path}/tracks/{}/items/{}", track.id, item.id);
                let next = track.items.get(index + 1).map(Arc::as_ref);
                check_item(project, item, next, &path, &mut problems);
            }
        }
    }
    problems
}

fn check_item(
    project: &Project,
    item: &Item,
    next: Option<&Item>,
    path: &str,
    problems: &mut Vec<Problem>,
) {
    let refused = refused_keys(item);
    if !refused.is_empty() {
        let refused = refused.join(", ");
        let message = format!(
            "a sequence item can't have {refused}: put it on the items in the sequence (edit_sequence)"
        );
        problems.push(Problem::new("sequence-field", path, message));
    }
    let id = item.sequence.as_deref().unwrap_or_default();
    let Some(sequence) = project.sequence(id) else {
        let message = format!("sequence \"{id}\" does not exist");
        problems.push(Problem::new("unknown-sequence", path, message));
        return;
    };
    let length = sequence_length(sequence);
    let used = item.in_frame.unwrap_or(0.0) + item.duration;
    if used > length {
        let message = format!(
            "uses frames up to {} but \"{id}\" is {} long: trim \"{}\" in the same edit",
            number::to_text(used),
            number::to_text(length),
            item.id
        );
        problems.push(Problem::new("sequence-range", path, message));
    }
    let is_next_joined = next.is_some_and(|next| next.transition_in.is_some());
    if item.transition_in.is_some() || is_next_joined {
        let message = format!(
            "a transition can't touch the sequence item \"{}\": clear it, or put it inside the sequence",
            item.id
        );
        problems.push(Problem::new("sequence-transition", path, message));
    }
}

fn refused_keys(item: &Item) -> Vec<String> {
    let value = item.to_value();
    let keys = value
        .as_object()
        .into_iter()
        .flat_map(|object| object.keys());
    keys.filter(|key| !SEQUENCE_ITEM_KEYS.contains(&key.as_str()))
        .cloned()
        .collect()
}

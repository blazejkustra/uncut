use indexmap::IndexMap;
use uncut_model::{Item, Media, Project};

/// What a change made outside Uncut did, in a few lines.
pub fn outside_lines(before: &Project, after: &Project) -> Vec<String> {
    let (items_before, items_after) = (items_of(before), items_of(after));
    let (media_before, media_after) = (media_of(before), media_of(after));
    let changed = items_after
        .iter()
        .filter(|(id, item)| items_before.get(*id).is_some_and(|old| old != *item))
        .map(|(id, _)| *id)
        .collect();
    let mut lines: Vec<_> = [
        line("Added", only_in(&items_after, &items_before)),
        line("Removed", only_in(&items_before, &items_after)),
        line("Changed", changed),
        line("Added media", only_in(&media_after, &media_before)),
        line("Removed media", only_in(&media_before, &media_after)),
    ]
    .into_iter()
    .flatten()
    .collect();
    if before.name != after.name {
        lines.push(format!("Renamed the project to \"{}\"", after.name));
    }
    if lines.is_empty() {
        lines.push("Changed the project's settings or track order".to_string());
    }
    lines
}

fn items_of(project: &Project) -> IndexMap<&str, &Item> {
    project
        .tracks
        .iter()
        .flat_map(|track| &track.items)
        .map(|item| (item.id.as_str(), item.as_ref()))
        .collect()
}

fn media_of(project: &Project) -> IndexMap<&str, &Media> {
    project
        .media
        .iter()
        .map(|media| (media.id.as_str(), media.as_ref()))
        .collect()
}

fn only_in<'a, T>(these: &IndexMap<&'a str, T>, those: &IndexMap<&str, T>) -> Vec<&'a str> {
    these
        .keys()
        .copied()
        .filter(|id| !those.contains_key(id))
        .collect()
}

fn line(verb: &str, ids: Vec<&str>) -> Option<String> {
    const NAMED: usize = 5;
    let named = &ids[..ids.len().min(NAMED)];
    let more = ids.len() - named.len();
    let list = named.join(", ");
    match (ids.len(), more) {
        (0, _) => None,
        (_, 0) => Some(format!("{verb} {list}")),
        _ => Some(format!("{verb} {list} and {more} more")),
    }
}

//! Graphics from the time when Uncut drew them as web pages. Nothing can draw them any more.

use std::sync::Arc;

use uncut_model::{Frame, Id, Item, ItemType, Project};

use crate::edit::FrameRange;
use crate::{Layout, flatten_sequences};

const MOST_PLACES: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct EndedGraphic {
    pub item: Id,
    pub from: Frame,
    pub to: Frame,
}

pub fn is_ended(item: &Item) -> bool {
    let source = item.src.as_deref();
    item.item_type == ItemType::Graphic && source.is_some_and(|source| !source.ends_with(".js"))
}

/// Those that a part of the film would show, in its order.
pub fn ended_graphics(project: &Arc<Project>, part: Option<FrameRange>) -> Vec<EndedGraphic> {
    let flat = flatten_sequences(project).unwrap_or_else(|_| Arc::clone(project));
    let layout = Layout::new(&flat.tracks);
    let (first, last) = part.map_or((0.0, f64::INFINITY), |part| (part.from, part.to));
    let mut ended = Vec::new();
    for (index, track) in flat.tracks.iter().enumerate() {
        if track.hidden == Some(true) {
            continue;
        }
        for (item, start) in track.items.iter().zip(layout.starts(index)) {
            let (from, to) = (start.max(first), (start + item.duration).min(last));
            if is_ended(item) && from < to {
                let item = item.id.clone();
                ended.push(EndedGraphic { item, from, to });
            }
        }
    }
    ended.sort_by(|one, other| one.from.total_cmp(&other.from));
    ended
}

/// "1 graphic from an older version of Uncut can't be drawn, 0:12 to 0:18."
pub fn ended_sentence(ended: &[EndedGraphic], fps: f64) -> Option<String> {
    let places = ended.iter().take(MOST_PLACES);
    let places = places.map(|it| format!("{} to {}", clock(it.from / fps), clock(it.to / fps)));
    let places = places.collect::<Vec<_>>().join(", ");
    match ended.len() {
        0 => None,
        1 => Some(format!(
            "1 graphic from an older version of Uncut can't be drawn, {places}."
        )),
        count => {
            let more = count.saturating_sub(MOST_PLACES);
            let more = (more > 0).then(|| format!(" and {more} more"));
            let more = more.unwrap_or_default();
            Some(format!(
                "{count} graphics from an older version of Uncut can't be drawn: {places}{more}."
            ))
        }
    }
}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField;

    use super::*;

    fn project() -> Arc<Project> {
        let graphic = |id: &str, file: &str, start: u32| {
            json!({ "id": id, "type": "graphic", "src": format!("graphics/{file}"),
                    "start": start, "duration": 180 })
        };
        let project = json!({
            "format": "uncut/0", "name": "Old",
            "canvas": { "width": 640, "height": 360, "fps": 30 },
            "media": [],
            "tracks": [
                { "id": "v", "kind": "video", "name": "Graphics", "items": [
                    graphic("a", "panel.html", 360),
                    graphic("b", "chart.js", 600),
                    graphic("c", "end.html", 900),
                ] },
                { "id": "h", "kind": "video", "name": "Hidden", "hidden": true, "items": [
                    graphic("d", "panel.html", 0),
                ] },
            ],
        });
        Arc::new(Project::from_value(project).unwrap())
    }

    #[test]
    fn graphics_that_nothing_draws_are_counted_with_their_places() {
        let project = project();
        let all = ended_graphics(&project, None);
        assert_eq!(
            ended_sentence(&all, 30.0).unwrap(),
            "2 graphics from an older version of Uncut can't be drawn: 0:12 to 0:18, 0:30 to 0:36."
        );
        let part = FrameRange {
            from: 450.0,
            to: 900.0,
        };
        let within = ended_graphics(&project, Some(part));
        assert_eq!(within[0].item, "a");
        assert_eq!(
            ended_sentence(&within, 30.0).unwrap(),
            "1 graphic from an older version of Uncut can't be drawn, 0:15 to 0:18."
        );
        assert_eq!(ended_sentence(&[], 30.0), None);
    }
}

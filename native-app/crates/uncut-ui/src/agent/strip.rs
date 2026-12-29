//! The film of a project in one thin line, for the card of a turn.

use uncut_model::timeline::{main_end, main_starts};
use uncut_model::{Item, Project};

/// The main track as blocks, in seconds.
#[derive(Clone, Debug, Default)]
pub struct Strip {
    pub length: f64,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub start: f64,
    pub end: f64,
    pub is_changed: bool,
}

/// Blocks that weren't there before count as changed.
pub fn strip(project: &Project, before: Option<&Project>) -> Strip {
    let fps = project.canvas.fps;
    let Some(main) = project.main_track() else {
        return Strip::default();
    };
    let old = before.and_then(|before| before.main_track());
    let is_same =
        |item: &Item| old.is_some_and(|track| track.items.iter().any(|it| it.as_ref() == item));
    let blocks = main.items.iter().zip(main_starts(&main.items));
    let blocks = blocks.map(|(item, start)| Block {
        start: start / fps,
        end: (start + item.duration) / fps,
        is_changed: before.is_some() && !is_same(item),
    });
    Strip {
        blocks: blocks.collect(),
        length: main_end(project) / fps,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField as _;

    use super::*;

    #[test]
    fn a_nested_clip_is_one_block_and_the_film_ends_with_its_last() {
        let text = |id: &str| json!({ "id": id, "type": "text", "text": id, "duration": 60 });
        let nested =
            json!({ "id": "shots", "type": "sequence", "sequence": "s", "in": 0, "duration": 120 });
        let track = |items| json!([{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": items }]);
        let project = json!({
            "format": "uncut/0", "name": "Film", "media": [],
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "tracks": track(json!([text("first"), nested, text("last")])),
            "sequences": [{ "id": "s", "name": "Shots", "tracks": track(json!([text("a"), text("b")])) }],
        });
        let strip = strip(&Project::from_value(project).unwrap(), None);
        let blocks: Vec<_> = strip.blocks.iter().map(|it| (it.start, it.end)).collect();
        assert_eq!(blocks, [(0.0, 2.0), (2.0, 6.0), (6.0, 8.0)]);
        assert_eq!(strip.length, 8.0);
    }
}

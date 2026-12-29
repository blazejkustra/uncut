//! Which item lies under a point of the picture.

use uncut_core::clip_box::Rect;
use uncut_core::{Timeline, Visual};
use uncut_model::{Frame, Id};
use uncut_render::{Content, Layer};
use uncut_scene::{Fonts, bounds_of};

use crate::Planner;
use crate::graphics::is_graphic;

/// Lays texts out to know where they are. Making one reads the fonts.
pub struct Places {
    planner: Planner,
}

impl Default for Places {
    fn default() -> Self {
        Self {
            planner: Planner::new(Fonts::load(&[])),
        }
    }
}

impl Places {
    /// The items at a point in canvas pixels, the topmost first. A graphic takes the whole picture.
    pub fn items_at(&mut self, timeline: &Timeline, frame: Frame, at: (f64, f64)) -> Vec<Id> {
        let layers = self.planner.plan(timeline, frame, &|_| None).plan.layers;
        let canvas = &timeline.project().canvas;
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: canvas.width,
            h: canvas.height,
        };
        let is_under = |visual: &&Visual| match visual.clip_box {
            Some(clip_box) => holds(&clip_box.area, at),
            None if is_graphic(&visual.item) => holds(&whole, at),
            None => {
                let own = layers.iter().filter(|layer| layer.item == visual.item.id);
                own.filter_map(drawn_area).any(|area| holds(&area, at))
            }
        };
        let visuals = timeline.visuals_at(frame);
        let under = visuals.iter().rev().filter(is_under);
        let mut items: Vec<Id> = under.map(|visual| visual.item.id.clone()).collect();
        items.dedup();
        items
    }
}

fn holds(area: &Rect, (x, y): (f64, f64)) -> bool {
    (area.x..=area.x + area.w).contains(&x) && (area.y..=area.y + area.h).contains(&y)
}

fn drawn_area(layer: &Layer) -> Option<Rect> {
    let Content::Nodes(lists) = &layer.content else {
        return None;
    };
    let areas = lists.iter().filter_map(|list| bounds_of(&list.commands));
    let area = areas.reduce(|all, area| all.union(area))?;
    Some(Rect {
        x: area.x0,
        y: area.y0,
        w: area.width(),
        h: area.height(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use uncut_model::{JsonField as _, Project};

    use super::*;

    #[test]
    fn the_topmost_item_comes_first_and_a_text_only_where_it_is() {
        let project = json!({
            "format": "uncut/0",
            "name": "Places",
            "canvas": { "width": 1000, "height": 500, "fps": 30 },
            "media": [{
                "id": "logo", "kind": "image", "name": "Logo", "path": "logo.png",
                "probe": { "width": 1000, "height": 500 },
            }],
            "tracks": [
                { "id": "over", "kind": "video", "name": "Over", "items": [{
                    "id": "words", "type": "text", "text": "Hello", "start": 0, "duration": 30,
                    "transform": { "x": 100, "y": 100, "w": 400 },
                }] },
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                    { "id": "photo", "type": "clip", "media": "logo", "duration": 30 },
                ] },
            ],
        });
        let project = Project::from_value(project).expect("a project");
        let timeline = Timeline::new(&Arc::new(project));
        let mut places = Places::default();
        let mut at = |x: f64, y: f64| places.items_at(&timeline, 10.0, (x, y));
        assert_eq!(at(900.0, 450.0), ["photo"]);
        assert_eq!(at(-5.0, 10.0), Vec::<Id>::new());
        let on_words = (100..500).step_by(20).any(|x| {
            let found = at(f64::from(x), 130.0);
            found == ["words", "photo"]
        });
        assert!(on_words);
    }
}

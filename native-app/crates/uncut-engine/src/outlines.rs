//! The boxes of the items in the picture and the letters of texts, for whoever moves or types them
//! there.

use uncut_components::{nodes, places, text_rotation};
use uncut_core::clip_box::Rect;
use uncut_core::plan::TextRuler;
use uncut_core::text::safe_margin;
use uncut_core::{Timeline, Visual};
use uncut_model::{Frame, Id, ItemType};
use uncut_render::{Content, Layer};
use uncut_scene::kurbo::Point;
use uncut_scene::{Fonts, NodeContent, TextNode, TextWidth, bounds_of};

use crate::graphics::is_graphic;
use crate::plan::rotation_of;
use crate::{Letters, Planner};

/// No text gets smaller than this share of its size to keep its words whole.
const SMALLEST: f64 = 0.2;

/// The box of an item as it rests at a frame, in canvas pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub item: Id,
    /// Before it is turned about its middle.
    pub area: Rect,
    /// In degrees, clockwise.
    pub turn: f64,
    /// A drawing over the whole picture, which has no place of its own.
    pub is_whole: bool,
}

/// Lays texts out to know where they are. Making one reads the fonts.
pub struct Outlines {
    planner: Planner,
}

impl Default for Outlines {
    fn default() -> Self {
        Self {
            planner: Planner::new(Fonts::load(&[])),
        }
    }
}

impl Outlines {
    /// Of everything that shows at the frame, the lowest first.
    pub fn at(&mut self, timeline: &Timeline, frame: Frame) -> Vec<Outline> {
        let layers = self.planner.plan(timeline, frame, &|_| None).plan.layers;
        let visuals = timeline.visuals_at(frame);
        let outlines = visuals.iter().filter_map(|visual| {
            let mut layers = layers.iter();
            let layer = layers.find(|layer| layer.item == visual.item.id);
            outline_of(visual, layer, timeline)
        });
        outlines.collect()
    }

    /// Of a text that shows at the frame.
    pub fn letters(&mut self, timeline: &Timeline, frame: Frame, id: &str) -> Option<Letters> {
        let visuals = timeline.visuals_at(frame);
        let visual = visuals.iter().find(|visual| visual.item.id == *id)?;
        let node = text_of(visual, timeline)?;
        let text = visual.item.text.as_deref().unwrap_or_default();
        Some(Letters::of(&self.planner.lay_out(&node), &places(text)))
    }

    /// The largest size up to its own at which no word of a text goes on in the next line, within the
    /// edge that titles keep free. None when it has that already.
    pub fn whole_words_size(&mut self, timeline: &Timeline, id: &str) -> Option<f64> {
        let project = timeline.project();
        let items = project.tracks.iter().flat_map(|track| &track.items);
        let item = items.into_iter().find(|item| item.id == *id)?;
        let middle = item.start? + (item.duration / 2.0).floor();
        let visuals = timeline.visuals_at(middle);
        let visual = visuals.iter().find(|visual| visual.item.id == *id)?;
        let mut node = text_of(visual, timeline)?;
        if let TextWidth::UpTo(most) = &mut node.style.width {
            let margin = safe_margin(&project.canvas, project.theme.as_ref());
            if *most > 2.0 * margin {
                *most -= margin;
            }
        }
        let size = node.style.size;
        let mut is_torn = |size: f64| {
            node.style.size = size;
            self.planner.lay_out(&node).is_torn
        };
        if !is_torn(size) {
            return None;
        }
        let (mut fits, mut tears) = (size * SMALLEST, size);
        while tears - fits > 1.0 {
            let half = (fits + tears) / 2.0;
            if is_torn(half) {
                tears = half;
            } else {
                fits = half;
            }
        }
        Some(fits.floor().max(1.0))
    }
}

impl TextRuler for Outlines {
    fn area(&mut self, timeline: &Timeline, frame: Frame, id: &str) -> Option<Rect> {
        let mut outlines = self.at(timeline, frame.floor()).into_iter();
        outlines.find(|it| it.item == id).map(|it| it.area)
    }

    fn whole_words_size(&mut self, timeline: &Timeline, id: &str) -> Option<f64> {
        Self::whole_words_size(self, timeline, id)
    }
}

fn text_of(visual: &Visual, timeline: &Timeline) -> Option<TextNode> {
    let node = nodes(visual, timeline.project()).pop()?;
    match node.content {
        NodeContent::Text(text) => Some(*text),
        _ => None,
    }
}

fn outline_of(visual: &Visual, layer: Option<&Layer>, timeline: &Timeline) -> Option<Outline> {
    let of = |area, turn| Outline {
        item: visual.item.id.clone(),
        area,
        turn,
        is_whole: false,
    };
    if let Some(clip_box) = visual.clip_box {
        return Some(of(clip_box.area, rotation_of(&visual.item).unwrap_or(0.0)));
    }
    if is_graphic(&visual.item) {
        let canvas = &timeline.project().canvas;
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: canvas.width,
            h: canvas.height,
        };
        return Some(Outline {
            is_whole: true,
            ..of(whole, 0.0)
        });
    }
    let layer = layer?;
    match visual.item.item_type {
        ItemType::Text => Some(of(framed_area(layer)?, text_rotation(&visual.item))),
        _ => Some(of(drawn_area(layer)?, 0.0)),
    }
}

fn framed_area(layer: &Layer) -> Option<Rect> {
    let Content::Nodes(lists) = &layer.content else {
        return None;
    };
    let frame = &lists.first()?.frame;
    let corner = frame.place * Point::ORIGIN;
    let [w, h] = frame.size;
    Some(Rect {
        x: corner.x,
        y: corner.y,
        w,
        h,
    })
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
    fn letters_have_their_places_and_words_stay_whole_in_a_smaller_size() {
        let of = |size: f64| {
            let project = json!({
                "format": "uncut/0",
                "name": "Letters",
                "canvas": { "width": 1080, "height": 1920, "fps": 30 },
                "media": [],
                "tracks": [{ "id": "over", "kind": "video", "name": "Over", "items": [{
                    "id": "words", "type": "text", "text": "[[Golden]] hour", "start": 0,
                    "duration": 30, "transform": { "x": 100, "y": 100, "w": 880 },
                    "style": { "size": size },
                }] }],
            });
            Timeline::new(&Arc::new(Project::from_value(project).expect("a project")))
        };
        let mut outlines = Outlines::default();
        let size = outlines.whole_words_size(&of(400.0), "words");
        let size = size.expect("a smaller size");
        assert!((150.0..350.0).contains(&size), "{size}");
        assert_eq!(outlines.whole_words_size(&of(size), "words"), None);

        let letters = outlines.letters(&of(size), 10.0, "words").expect("letters");
        let (first, last, second) = (letters.at(2), letters.at(8), letters.at(11));
        assert!(first.x < last.x && first.line == last.line, "{letters:?}");
        assert_eq!((second.line, letters.nearest(-5.0, 1e5)), (1, 11));
        assert_eq!(letters.lines_away(11, -1), 2);
        assert_eq!(letters.between(2..15).len(), 2);
    }

    #[test]
    fn a_text_has_the_box_of_its_letters_and_a_clip_its_own() {
        let project = json!({
            "format": "uncut/0",
            "name": "Outlines",
            "canvas": { "width": 1000, "height": 500, "fps": 30 },
            "media": [{
                "id": "logo", "kind": "image", "name": "Logo", "path": "logo.png",
                "probe": { "width": 1000, "height": 500 },
            }],
            "tracks": [
                { "id": "over", "kind": "video", "name": "Over", "items": [{
                    "id": "words", "type": "text", "text": "Hello", "start": 0, "duration": 30,
                    "transform": { "x": 100, "y": 120, "w": 400, "rotate": 30 },
                    "style": { "size": 50 },
                }] },
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [{
                    "id": "photo", "type": "clip", "media": "logo", "duration": 30,
                    "transform": { "x": 10, "y": 20, "w": 300, "h": 150, "rotate": -45 },
                }] },
            ],
        });
        let project = Project::from_value(project).expect("a project");
        let timeline = Timeline::new(&Arc::new(project));
        let found = Outlines::default().at(&timeline, 10.0);
        let [photo, words] = &found[..] else {
            panic!("{found:?}")
        };
        let place = |outline: &Outline| {
            let Rect { x, y, w, .. } = outline.area;
            (outline.item.as_str().to_owned(), [x, y, w], outline.turn)
        };
        assert_eq!(place(photo), ("photo".into(), [10.0, 20.0, 300.0], -45.0));
        assert_eq!(place(words), ("words".into(), [100.0, 120.0, 400.0], 30.0));
        assert!((40.0..90.0).contains(&words.area.h), "{}", words.area.h);
    }
}

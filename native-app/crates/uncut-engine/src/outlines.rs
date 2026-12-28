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
    /// Of everything that shows at the frame, the lowest first. Captions in two languages have one
    /// box around both.
    pub fn at(&mut self, timeline: &Timeline, frame: Frame) -> Vec<Outline> {
        let layers = self.planner.plan(timeline, frame, &|_| None).plan.layers;
        let visuals = timeline.visuals_at(frame);
        let mut outlines: Vec<Outline> = Vec::new();
        for visual in &visuals {
            let is_known = outlines.iter().any(|it| it.item == visual.item.id);
            if !is_known && let Some(outline) = outline_of(visual, &layers, timeline) {
                outlines.push(outline);
            }
        }
        outlines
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

fn outline_of(visual: &Visual, layers: &[Layer], timeline: &Timeline) -> Option<Outline> {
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
    let own = layers.iter().filter(|layer| layer.item == visual.item.id);
    let around = |areas: Vec<Rect>| areas.into_iter().reduce(union);
    match visual.item.item_type {
        ItemType::Text => {
            let area = around(own.filter_map(framed_area).collect())?;
            Some(of(area, text_rotation(&visual.item)))
        }
        _ => Some(of(around(own.filter_map(drawn_area).collect())?, 0.0)),
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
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
    use uncut_core::captions::CaptionsRequest;
    use uncut_core::plan::Desk;
    use uncut_core::transcript::{Speech, Transcript};
    use uncut_model::{JsonField as _, Op, Project};

    use super::*;
    use crate::Places;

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
    fn captions_in_two_languages_have_one_box_around_both() {
        let project = json!({
            "format": "uncut/0",
            "name": "Languages",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "talk", "kind": "video", "name": "talk", "path": "talk.mp4",
                "probe": { "frames": 60, "fps": 30, "hasAudio": true } }],
            "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                { "id": "a", "type": "clip", "media": "talk", "in": 0, "duration": 60 }] }],
        });
        let heard = json!({ "hasAudio": true, "language": "en", "seconds": 2,
            "words": [{ "text": "Hello.", "start": 0, "end": 1.5 }] });
        let speech = Speech::of(Transcript::from_analysis(&heard).expect("a transcript"));
        let after = |desk: &Desk, ops: &[Op]| Desk::new(desk.draft(ops).expect("a project"));
        let desk = Desk::new(Arc::new(Project::from_value(project).expect("a project")));
        let request = CaptionsRequest::new("talk".to_owned());
        let made = desk.make_captions(&speech, &request).expect("captions");
        let desk = after(&desk, &made.plan.ops);
        let mut items = desk.project().tracks.iter().flat_map(|track| &track.items);
        let captions = items.find(|item| item.item_type == ItemType::Captions);
        let id = captions.expect("captions").id.clone();
        let texts = [("w0".to_owned(), "Cześć.".to_owned())];
        let plan = desk.translate_captions(&id, "pl", Some("en"), &texts);
        let desk = after(&desk, &plan.expect("a translation").ops);

        let captions = |languages: &[Option<&str>]| {
            let plan = desk.show_captions(&id, languages).expect("the languages");
            let timeline = Timeline::new(after(&desk, &plan.ops).project());
            let mut found = Outlines::default().at(&timeline, 20.0);
            found.retain(|it| it.item == id);
            assert_eq!(found.len(), 1);
            let middle = found[0].area.x + found[0].area.w / 2.0;
            let mut places = Places::default();
            let mut is_on = |y: f64| places.items_at(&timeline, 20.0, (middle, y))[0] == id;
            let area = found[0].area;
            let hits = (0..40).filter(|part| is_on(area.y + area.h * f64::from(*part) / 40.0));
            (area.h, hits.count() as f64 * area.h / 40.0)
        };
        let (one, both) = (captions(&[None]), captions(&[None, Some("pl")]));
        assert!(both.0 > one.0 * 1.5, "{one:?} {both:?}");
        assert!(both.1 > one.1 * 1.4, "{one:?} {both:?}");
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

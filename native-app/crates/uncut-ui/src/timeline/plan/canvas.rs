//! A new shape of the canvas, with what lies on it moved and scaled along.

use uncut_model::{
    Canvas, Item, ItemType, JsonField as _, Keyframe, Object, Op, Project, Transform, UpdateItem,
};

use super::Plan;
use super::boxes::{keys_field, transform_field};
use super::item::{one, set_project};

pub const SIDES: (f64, f64) = (16.0, 8192.0);

/// A side of the canvas is even, as video files want it.
pub fn canvas_side(side: f64) -> f64 {
    ((side / 2.0).round() * 2.0).clamp(SIDES.0, SIDES.1)
}

#[derive(Clone, Copy)]
struct Change {
    from: (f64, f64),
    to: (f64, f64),
}

impl Change {
    fn across(self) -> f64 {
        self.to.0 / self.from.0
    }

    fn down(self) -> f64 {
        self.to.1 / self.from.1
    }

    /// What fit before still fits.
    fn sizes(self) -> f64 {
        self.across().min(self.down())
    }

    /// The middle of a box keeps its share of the canvas.
    fn place(self, at: f64, side: Option<f64>, share: f64) -> f64 {
        let half = side.unwrap_or(0.0) / 2.0;
        ((at + half) * share - half * self.sizes()).round()
    }

    fn is_whole(self, it: &Transform) -> bool {
        let is_at_the_corner = it.x.unwrap_or(0.0) == 0.0 && it.y.unwrap_or(0.0) == 0.0;
        is_at_the_corner && (it.w, it.h) == (Some(self.from.0), Some(self.from.1))
    }

    fn transform(self, it: &Transform) -> Transform {
        let side = |side: f64| (side * self.sizes()).round().max(1.0);
        if self.is_whole(it) {
            return Transform {
                x: Some(0.0),
                y: Some(0.0),
                w: Some(self.to.0),
                h: Some(self.to.1),
                ..it.clone()
            };
        }
        Transform {
            x: it.x.map(|x| self.place(x, it.w, self.across())),
            y: it.y.map(|y| self.place(y, it.h, self.down())),
            w: it.w.map(side),
            h: it.h.map(side),
            radius: it.radius.map(|it| (it * self.sizes()).round()),
            ..it.clone()
        }
    }

    fn keys(self, keys: &[Keyframe], it: &Transform) -> Vec<Keyframe> {
        let (w, h) = match self.is_whole(it) {
            true => (None, None),
            false => (it.w, it.h),
        };
        let moved = |key: &Keyframe| Keyframe {
            x: key.x.map(|x| self.place(x, w, self.across())),
            y: key.y.map(|y| self.place(y, h, self.down())),
            ..key.clone()
        };
        keys.iter().map(moved).collect()
    }

    fn style(self, style: &Object) -> Object {
        let mut style = style.clone();
        if let Some(size) = style.get("size").and_then(|it| it.as_f64()) {
            let size = (size * self.sizes()).round().max(1.0);
            style.insert("size".into(), size.into());
        }
        let stroke = style.get_mut("stroke").and_then(|it| it.as_object_mut());
        if let Some((stroke, width)) =
            stroke.and_then(|it| it.get("width")?.as_f64().map(|width| (it, width)))
        {
            let width = (width * self.sizes() * 100.0).round() / 100.0;
            stroke.insert("width".into(), width.into());
        }
        style
    }

    fn item(self, item: &Item) -> Object {
        let mut set = Object::new();
        if matches!(item.item_type, ItemType::Audio) {
            return set;
        }
        let transform = item.transform.clone().unwrap_or_else(Transform::new);
        if item.transform.is_some() {
            set.extend([transform_field(self.transform(&transform))]);
        }
        if let Some(keys) = item.keys.as_ref().filter(|keys| !keys.is_empty()) {
            set.extend([keys_field(self.keys(keys, &transform))]);
        }
        if let Some(style) = &item.style {
            set.extend(one("style", self.style(style).to_value()));
        }
        let now = item.to_value();
        set.retain(|key, value| now.get(key) != Some(value));
        set
    }
}

/// What lies on the canvas goes along with its new shape, unless every place is to stay.
pub fn resize_canvas(project: &Project, (width, height): (f64, f64), keeps_places: bool) -> Plan {
    let now = &project.canvas;
    let next = Canvas {
        width: canvas_side(width),
        height: canvas_side(height),
        ..now.clone()
    };
    if (next.width, next.height) == (now.width, now.height) {
        return Plan::default();
    }
    let change = Change {
        from: (now.width, now.height),
        to: (next.width, next.height),
    };
    let summary = format!("Canvas {} × {}", next.width, next.height);
    let mut plan = set_project(project, one("canvas", next.to_value()), summary);
    if !keeps_places {
        let items = project.tracks.iter().flat_map(|track| &track.items);
        plan.ops.extend(items.filter_map(|item| {
            let set = change.item(item);
            (!set.is_empty()).then(|| Op::from(UpdateItem::new(item.id.clone(), set)))
        }));
    }
    plan
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::super::board::tests::board;
    use super::*;

    #[test]
    fn a_new_shape_takes_along_what_lies_on_the_canvas() {
        let board = board(
            json!([{ "id": "main", "kind": "video", "role": "main", "name": "Main",
            "items": [
                { "id": "whole", "type": "clip", "media": "m", "in": 0, "duration": 30,
                  "transform": { "x": 0, "y": 0, "w": 1920, "h": 1080 } },
                { "id": "small", "type": "clip", "media": "m", "in": 0, "duration": 30,
                  "transform": { "x": 1440, "y": 0, "w": 480, "h": 270 } },
            ] }]),
        );
        let made = |keeps| {
            let plan = resize_canvas(&board.project, (1080.0, 1920.0), keeps);
            let made = board.desk().draft(&plan.ops).unwrap();
            let items = &made.tracks[0].items;
            let place = |index: usize| {
                let it = items[index].transform.clone().unwrap();
                (it.x.unwrap(), it.y.unwrap(), it.w.unwrap(), it.h.unwrap())
            };
            (place(0), place(1))
        };
        let along = ((0.0, 0.0, 1080.0, 1920.0), (810.0, 164.0, 270.0, 152.0));
        assert_eq!(made(false), along);
        let kept = ((0.0, 0.0, 1920.0, 1080.0), (1440.0, 0.0, 480.0, 270.0));
        assert_eq!(made(true), kept);
        assert_eq!(
            resize_canvas(&board.project, (1919.6, 1080.0), false).ops,
            []
        );
    }
}

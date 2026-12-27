//! The elements of the selected graphic, picked and moved where they are drawn.

use std::sync::Arc;

use gpui::{App, Context, CursorStyle, Modifiers, MouseDownEvent, Pixels, Point as Place, Window};
use uncut_core::clip_box::Rect;
use uncut_engine::NodeBox;
use uncut_model::{GraphicElementEdit, Id, ItemType, Object};
use uncut_script::FoundElements;

use super::handles::{Sight, paint_box};
use super::shape::{Point, Shape};
use super::snap::{Guide, Lines};
use super::{Hover, OnPicture, is_pulled};
use crate::elements::element_of;
use crate::parts::{hold, release_hold};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::change_element;
use crate::values::{Keep, apply};

/// Points around an element that belong to it, so that a thin one can be taken.
const SLACK: f64 = 6.0;

/// The selected graphic, with what shows of it.
struct Graphic {
    item: Id,
    found: Arc<FoundElements>,
    boxes: Vec<NodeBox>,
    chosen: Option<String>,
}

/// An element that is held.
pub struct HeldElement {
    item: Id,
    found: Arc<FoundElements>,
    node: NodeBox,
    /// How far it was moved before.
    moved: [f64; 2],
    from: Point,
    pressed: Place<Pixels>,
    lines: Lines,
    /// What a click without a move picks.
    under: Option<String>,
    /// None until it moved.
    pub to: Option<Carried>,
}

#[derive(Clone, Debug, Default)]
pub struct Carried {
    by: Point,
    pub guides: Vec<Guide>,
    pub note: String,
}

fn area_of(node: &NodeBox) -> Rect {
    Rect {
        x: node.area.x0,
        y: node.area.y0,
        w: node.area.width(),
        h: node.area.height(),
    }
}

fn shape_of(node: &NodeBox) -> Shape {
    Shape {
        area: area_of(node),
        turn: 0.0,
    }
}

impl Graphic {
    /// The topmost element at a point, else one right beside it.
    fn at(&self, at: Point, slack: f64) -> Option<&NodeBox> {
        let topmost = |slack| {
            let mut boxes = self.boxes.iter().rev();
            boxes.find(|one| one.holds(at, slack))
        };
        topmost(0.0).or_else(|| topmost(slack))
    }

    fn chosen(&self) -> Option<&NodeBox> {
        let chosen = self.chosen.as_deref()?;
        self.boxes.iter().find(|one| &*one.id == chosen)
    }

    /// The boxes that stay when one is moved.
    fn beside(&self, moved: &NodeBox) -> Vec<Rect> {
        let mut inside = false;
        let others = self.boxes.iter().filter(|one| {
            inside = one.id == moved.id || (inside && one.depth > moved.depth);
            !inside && one.area != moved.area
        });
        others.map(area_of).collect()
    }
}

impl HeldElement {
    fn aim(&self, at: Point, is_level: bool, snaps: bool) -> Carried {
        let mut by = (at.0 - self.from.0, at.1 - self.from.1);
        let is_across = by.0.abs() > by.1.abs();
        if is_level && is_across {
            by.1 = 0.0;
        } else if is_level {
            by.0 = 0.0;
        }
        let shape = shape_of(&self.node);
        let (more, guides) = match snaps {
            true => self.lines.pull(shape.moved(by).area),
            false => Default::default(),
        };
        if !is_level || is_across {
            by.0 += more.0;
        }
        if !is_level || !is_across {
            by.1 += more.1;
        }
        let guides = guides.into_iter().filter(|guide| {
            let is_of_across = matches!(guide, Guide::Upright(_));
            !is_level || is_of_across == is_across
        });
        let area = shape.moved(by).area;
        Carried {
            by,
            guides: guides.collect(),
            note: format!("{}, {}", area.x.round(), area.y.round()),
        }
    }

    /// Its x and y with a way on the canvas added. Where the script put it, it has none.
    fn change(&self, by: Point) -> Object {
        let way = self.node.way(by.0, by.1);
        let set = ["x", "y"].into_iter().zip(self.moved).zip(way);
        let set = set.map(|((axis, before), way)| {
            let now = ((before + way) * 100.0).round() / 100.0;
            let now = (now != 0.0).then_some(now);
            (axis.to_string(), now.into())
        });
        set.collect()
    }
}

impl OnPicture {
    pub(super) fn selected_graphic(&self, cx: &App) -> Option<(Arc<Board>, Id)> {
        let session = self.models.session.read(cx);
        let [only] = &session.selected[..] else {
            return None;
        };
        let board = session.kept_board()?;
        let is_graphic = board.clip(only)?.item.item_type == ItemType::Graphic;
        is_graphic.then(|| (board, only.clone()))
    }

    fn graphic(&self, cx: &App) -> Option<Graphic> {
        let (board, item) = self.selected_graphic(cx)?;
        let place = board.find(&item)?;
        if board.lock_of(place).is_some() {
            return None;
        }
        let elements = self.models.elements.read(cx);
        let found = elements.found(&board.project, &board.at(place).item)?;
        let frame = self.models.transport.read(cx).frame().floor();
        let boxes = elements.boxes(&item, frame).iter();
        let boxes = boxes.filter(|one| element_of(found, &one.id).is_some());
        let chosen = elements.chosen(&item, self.models.session.read(cx));
        Some(Graphic {
            found: found.clone(),
            boxes: boxes.cloned().collect(),
            chosen: chosen.map(str::to_owned),
            item,
        })
    }

    pub(super) fn measure_elements(&self, cx: &mut Context<Self>) {
        let transport = self.models.transport.read(cx);
        if transport.is_playing() || self.is_off(cx) {
            return;
        }
        let frame = transport.frame().floor();
        if let Some((_, item)) = self.selected_graphic(cx) {
            let elements = self.models.elements.clone();
            elements.update(cx, |elements, cx| elements.measure(&item, frame, cx));
        }
    }

    /// Whether another item lies over the graphic there.
    fn is_covered(&mut self, item: &Id, at: Point, cx: &App) -> bool {
        let outlines = self.outlines(cx).iter().rev();
        let mut above = outlines.take_while(|outline| outline.item != *item);
        above.any(|outline| !outline.is_whole && Shape::from(outline).holds(at))
    }

    pub(super) fn element_at(&mut self, at: Point, sight: &Sight, cx: &App) -> Option<String> {
        let graphic = self.graphic(cx)?;
        let under = graphic.at(at, SLACK / sight.scale)?.id.to_string();
        (!self.is_covered(&graphic.item, at, cx)).then_some(under)
    }

    fn choose(&self, item: &Id, key: Option<&str>, cx: &mut Context<Self>) {
        let elements = self.models.elements.clone();
        elements.update(cx, |elements, cx| elements.choose(item, key, cx));
    }

    /// Picks the element under the pointer and holds it. The one that is picked already stays in the
    /// hand wherever it is seen. False when there is none.
    pub(super) fn take_element(
        &mut self,
        event: &MouseDownEvent,
        sight: &Sight,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_more = event.modifiers.platform || event.modifiers.shift;
        let Some(graphic) = self.graphic(cx).filter(|_| !is_more) else {
            return false;
        };
        let at = sight.on_canvas(event.position);
        let Some(under) = self.element_at(at, sight, cx) else {
            self.choose(&graphic.item, None, cx);
            return false;
        };
        let chosen = graphic.chosen().filter(|one| one.holds(at, 0.0));
        let is_under = |one: &&NodeBox| *one.id == *under;
        let node = chosen.or_else(|| graphic.boxes.iter().rev().find(is_under));
        let Some(node) = node.cloned() else {
            return false;
        };
        let lines = self.lines(sight, cx);
        let lines = graphic.beside(&node).into_iter().fold(lines, Lines::beside);
        self.choose(&graphic.item, Some(&node.id), cx);
        self.element = Some(HeldElement {
            moved: self.moved_before(&graphic.item, &node.id, cx),
            item: graphic.item,
            found: graphic.found,
            node,
            from: at,
            pressed: event.position,
            lines,
            under: Some(under),
            to: None,
        });
        let this = cx.weak_entity();
        let give_up = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.give_up(window, cx)).ok();
        };
        hold(give_up, cx);
        cx.notify();
        true
    }

    fn moved_before(&self, item: &Id, key: &str, cx: &App) -> [f64; 2] {
        let board = self.models.session.read(cx).kept_board();
        let clip = board.as_ref().and_then(|board| board.clip(item));
        let edits = clip.and_then(|clip| clip.item.elements.as_ref());
        let edit = edits.and_then(|edits| edits.get(key));
        let of = |axis: fn(&GraphicElementEdit) -> Option<f64>| edit.and_then(axis).unwrap_or(0.0);
        [of(|edit| edit.x), of(|edit| edit.y)]
    }

    pub(super) fn carry_element(
        &mut self,
        at: Place<Pixels>,
        keys: &Modifiers,
        sight: &Sight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snaps = self.models.stage.read(cx).snapping != keys.platform;
        let Some(held) = &mut self.element else {
            return;
        };
        if held.to.is_none() && !is_pulled(at - held.pressed) {
            return;
        }
        let to = held.aim(sight.on_canvas(at), keys.shift, snaps);
        let by = to.by;
        held.to = Some(to);
        self.keep_element(by, Keep::Draft, window, cx);
        cx.notify();
    }

    fn keep_element(&self, by: Point, keep: Keep, window: &mut Window, cx: &mut Context<Self>) {
        let Some(held) = &self.element else { return };
        let (id, key) = (&held.item, &*held.node.id);
        let planned = |board: &Board, _: f64| {
            change_element(board, id, &held.found, key, held.change(by), "Move")
        };
        apply(&self.models, keep, planned, window, cx);
    }

    /// False when none was held.
    pub(super) fn drop_element(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(held) = &self.element else {
            return false;
        };
        release_hold(cx);
        let by = held.to.as_ref().map(|to| to.by);
        if let Some(by) = by {
            self.keep_element(by, Keep::Edit, window, cx);
        }
        let Some(held) = self.element.take() else {
            return false;
        };
        match by {
            Some(by) => {
                let elements = self.models.elements.clone();
                elements.update(cx, |elements, cx| {
                    elements.shift_box(&held.node.id, by, cx);
                });
            }
            None => self.choose(&held.item, held.under.as_deref(), cx),
        }
        cx.notify();
        true
    }

    /// Back to the whole graphic. False when none of its elements is picked, or one is held.
    pub(super) fn leave_element(&self, cx: &mut Context<Self>) -> bool {
        let graphic = self.graphic(cx).filter(|_| self.element.is_none());
        let Some(graphic) = graphic.filter(|graphic| graphic.chosen.is_some()) else {
            return false;
        };
        self.choose(&graphic.item, None, cx);
        true
    }

    /// None where the pointer is over no element.
    pub(super) fn element_cursor(&self, cx: &App) -> Option<CursorStyle> {
        if let Some(held) = &self.element {
            let is_moving = held.to.is_some();
            return Some(match is_moving {
                true => CursorStyle::ClosedHand,
                false => CursorStyle::OpenHand,
            });
        }
        let Some(Hover::Element(key)) = &self.hover else {
            return None;
        };
        let graphic = self.graphic(cx)?;
        Some(match graphic.chosen.as_ref() == Some(key) {
            true => CursorStyle::OpenHand,
            false => CursorStyle::PointingHand,
        })
    }

    pub(super) fn has_element(&self, cx: &App) -> bool {
        self.graphic(cx).is_some_and(|it| it.chosen().is_some())
    }

    pub(super) fn paint_elements(&self, sight: &Sight, window: &mut Window, cx: &App) {
        let Some(graphic) = self.graphic(cx) else {
            return;
        };
        if let Some(Hover::Element(key)) = &self.hover
            && self.element.is_none()
            && graphic.chosen.as_ref() != Some(key)
            && let Some(node) = graphic.boxes.iter().rev().find(|one| *one.id == **key)
        {
            paint_box(
                sight,
                &shape_of(node),
                theme::faded(0x4a9eff, 0.7),
                1.0,
                window,
            );
        }
        if let Some(node) = graphic.chosen() {
            let to = self.element.as_ref().and_then(|held| held.to.as_ref());
            let shape = shape_of(node).moved(to.map_or((0.0, 0.0), |to| to.by));
            paint_box(sight, &shape, theme::ACCENT, 1.5, window);
        }
    }

    /// What a test compares: where the elements are in the window, and the picked one.
    #[cfg(feature = "driver")]
    pub(super) fn told_elements(&self, cx: &App) -> serde_json::Value {
        use serde_json::json;
        let Some((graphic, sight)) = self.graphic(cx).zip(self.sight(cx)) else {
            return json!(null);
        };
        let boxes = graphic.boxes.iter().map(|one| {
            let shape = shape_of(one);
            let at = sight.in_window(shape.middle());
            let Rect { x, y, w, h } = shape.area;
            json!({
                "key": *one.id, "area": [x, y, w, h],
                "at": [f32::from(at.x), f32::from(at.y)],
            })
        });
        json!({ "boxes": boxes.collect::<Vec<_>>(), "chosen": graphic.chosen })
    }
}

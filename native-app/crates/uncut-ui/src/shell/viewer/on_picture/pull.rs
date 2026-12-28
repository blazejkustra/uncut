//! What is held in the picture, and the edit it becomes.

use gpui::{Pixels, Point as Place};
use uncut_model::{Id, ItemType};

use super::shape::{Grip, Manner, Point, Shape};
use super::snap::{Guide, Lines};
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan::{Placement, Planned, for_all, put};
use crate::values::{Value, picture_box, read, text_look};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    Move,
    Size(Grip),
    Turn,
}

/// An item that is moved, as it was when that began.
#[derive(Clone, Debug)]
pub struct Moving {
    pub id: Id,
    pub shape: Shape,
    pub is_text: bool,
    pub can_grow: bool,
    x: f64,
    y: f64,
    w: Option<f64>,
    size: f64,
    /// How much larger the box is than its own numbers say.
    grown: f64,
    /// Its place is that of its lower edge.
    hangs: bool,
}

/// The pointer on the canvas, and what the keys ask of it.
#[derive(Clone, Copy, Debug)]
pub struct Aim {
    pub at: Point,
    pub shift: bool,
    pub from_middle: bool,
    pub snaps: bool,
}

pub struct Held {
    pub pull: Pull,
    pub from: Point,
    pub pressed: Place<Pixels>,
    pub items: Vec<Moving>,
    pub lines: Lines,
    /// What a click without a move selects.
    pub under: Option<Id>,
    /// Where everything goes. None until it moved.
    pub to: Option<Aimed>,
}

#[derive(Clone, Debug, Default)]
pub struct Aimed {
    pub places: Vec<(Id, Placement)>,
    pub guides: Vec<Guide>,
    pub note: String,
    pub verb: &'static str,
}

/// How a text that was pulled lies once its lines are laid out again.
pub type Measure<'a> = dyn FnMut(&Id, &Placement) -> Option<Shape> + 'a;

impl Moving {
    pub fn new(board: &Board, clip: &Clip, shape: Shape, frame: f64) -> Self {
        let item = &clip.item;
        let is_captions = item.item_type == ItemType::Captions;
        let is_text = item.item_type == ItemType::Text || is_captions;
        let place = is_text.then(|| text_look(board, item).place);
        Self {
            id: item.id.clone(),
            shape,
            is_text,
            can_grow: !is_captions,
            x: read(board, clip, Value::X, frame),
            y: read(board, clip, Value::Y, frame),
            w: place.and_then(|place| place.w),
            size: place.map_or(0.0, |place| place.size),
            grown: match is_text {
                true => 1.0,
                false => picture_box(board, clip, frame).grown,
            },
            hangs: item.anchor.as_deref() == Some("bottom"),
        }
    }

    /// Where its own numbers have to be for it to lie like that.
    fn corner(&self, now: &Shape) -> (Option<f64>, Option<f64>) {
        let (before, now) = (self.shape.area, now.area);
        let lower = if self.hangs { now.h - before.h } else { 0.0 };
        let inside = |grew: f64| grew * (1.0 - 1.0 / self.grown) / 2.0;
        (
            Some(self.x + now.x - before.x + inside(now.w - before.w)),
            Some(self.y + now.y - before.y + inside(now.h - before.h) + lower),
        )
    }

    pub fn moved(&self, by: Point) -> (Id, Placement) {
        let (x, y) = self.corner(&self.shape.moved(by));
        let place = Placement {
            x: x.filter(|_| by.0 != 0.0),
            y: y.filter(|_| by.1 != 0.0),
            ..Placement::default()
        };
        (self.id.clone(), place)
    }

    fn sized(&self, now: &Shape, grip: Grip, manner: Manner, measure: &mut Measure) -> Placement {
        let (x, y) = self.corner(now);
        if !self.is_text {
            return Placement {
                x,
                y,
                w: Some(now.area.w / self.grown),
                h: Some(now.area.h / self.grown),
                ..Placement::default()
            };
        }
        let grown = now.area.w / self.shape.area.w.max(1.0);
        let placed = Placement {
            x,
            y,
            w: match grip.is_corner() {
                true => self.w.map(|w| w * grown),
                false => Some(now.area.w),
            },
            size: grip.is_corner().then_some(self.size * grown),
            ..Placement::default()
        };
        let Some(laid) = measure(&self.id, &placed) else {
            return placed;
        };
        let size = (laid.area.w, laid.area.h);
        let settled = self.shape.sized(size, Shape::fixed(grip, manner));
        let (x, y) = self.corner(&settled);
        Placement { x, y, ..placed }
    }
}

impl Held {
    /// Where things go with the pointer there.
    pub fn aim(&self, aim: &Aim, measure: &mut Measure) -> Aimed {
        match self.pull {
            Pull::Move => self.move_to(aim),
            Pull::Size(grip) => self.size_to(grip, aim, measure),
            Pull::Turn => self.turn_to(aim),
        }
    }

    fn move_to(&self, aim: &Aim) -> Aimed {
        let mut by = (aim.at.0 - self.from.0, aim.at.1 - self.from.1);
        if aim.shift {
            match by.0.abs() > by.1.abs() {
                true => by.1 = 0.0,
                false => by.0 = 0.0,
            }
        }
        let all = super::shape::around(self.items.iter().map(|item| item.shape.moved(by)));
        let (more, guides) = match all.filter(|_| aim.snaps) {
            Some(all) => self.lines.pull(all),
            None => Default::default(),
        };
        let keeps = |by: f64, more: f64| match aim.shift && by == 0.0 {
            true => 0.0,
            false => by + more,
        };
        let by = (keeps(by.0, more.0), keeps(by.1, more.1));
        let first = self.items.first().map(|item| item.shape.moved(by).area);
        Aimed {
            places: self.items.iter().map(|item| item.moved(by)).collect(),
            guides,
            note: first.map_or(String::new(), |area| {
                format!("{}, {}", whole(area.x), whole(area.y))
            }),
            verb: "Move",
        }
    }

    fn size_to(&self, grip: Grip, aim: &Aim, measure: &mut Measure) -> Aimed {
        let Some(item) = self.items.first() else {
            return Aimed::default();
        };
        let by = (aim.at.0 - self.from.0, aim.at.1 - self.from.1);
        let manner = Manner {
            is_free: aim.shift && !item.is_text,
            from_middle: aim.from_middle,
        };
        let pulled = item.shape.pulled(grip, by, manner);
        let (pulled, guides) = match aim.snaps {
            true => self.lines.size(&item.shape, pulled, grip, manner),
            false => (pulled, Vec::new()),
        };
        let to = item.sized(&pulled, grip, manner, measure);
        let note = match to.size {
            Some(size) => format!("Size {}", whole(size)),
            None if item.is_text => format!("{} wide", whole(pulled.area.w)),
            None => format!("{} × {}", whole(pulled.area.w), whole(pulled.area.h)),
        };
        Aimed {
            places: vec![(item.id.clone(), to)],
            guides,
            note,
            verb: "Resize",
        }
    }

    fn turn_to(&self, aim: &Aim) -> Aimed {
        let Some(item) = self.items.first() else {
            return Aimed::default();
        };
        let turned = item.shape.turned_from(self.from, aim.at, aim.shift);
        let to = Placement {
            turn: Some(turned.turn),
            ..Placement::default()
        };
        Aimed {
            places: vec![(item.id.clone(), to)],
            guides: Vec::new(),
            note: Value::Rotation.write(turned.turn, 1.0),
            verb: "Turn",
        }
    }
}

impl Aimed {
    pub fn plan(&self, board: &Board, frame: f64) -> Planned {
        let ids: Vec<Id> = self.places.iter().map(|(id, _)| id.clone()).collect();
        for_all(board, &ids, |board, id| {
            let mut places = self.places.iter();
            let place = places.find(|(it, _)| it == id).map(|(_, place)| place);
            put(
                board,
                id,
                &place.copied().unwrap_or_default(),
                frame,
                self.verb,
            )
        })
    }
}

fn whole(value: f64) -> String {
    crate::number::with_unit(value.round(), 1.0, "")
}

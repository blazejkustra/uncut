//! An item that was changed after it got a new shape, as it would be had the change been made before.
//! What is still as the new shape gave it becomes what it was, zooms too when only their times are
//! others, and what is new comes along.

use uncut_model::{Canvas, Item, ItemType, JsonField as _, Keyframe, MadeFor, Media, Object};

use super::memory::with_fields;
use super::stage::Stage;
use crate::clip_box::ClipBox;
use crate::keys::KeyProperty;
use crate::plan::item_box::{item_box, keys_field, keys_of};

const PLACE: [&str; 6] = ["x", "y", "w", "h", "scale", "fit"];
/// Nobody sees a picture that is off by less than this, in pixels and as a share of its size.
const NEAR: f64 = 1.0;
const NEAR_SIZE: f64 = 0.002;

/// Where a picture is in the canvas: its middle and its width.
#[derive(Clone, Copy)]
struct Place {
    x: f64,
    y: f64,
    width: f64,
}

impl Place {
    fn of(shown: &ClipBox) -> Self {
        let (x, y) = shown.area.middle();
        Self {
            x,
            y,
            width: shown.content.w,
        }
    }

    fn is_near(&self, other: &Self) -> bool {
        (self.x - other.x).abs() < NEAR
            && (self.y - other.y).abs() < NEAR
            && (self.width / other.width - 1.0).abs() < NEAR_SIZE
    }

    fn towards(&self, other: &Self, share: f64) -> Self {
        let mix = |from: f64, to: f64| from + (to - from) * share;
        Self {
            x: mix(self.x, other.x),
            y: mix(self.y, other.y),
            width: mix(self.width, other.width),
        }
    }

    /// How far it is on the way from one place to another. None when it isn't on that way.
    fn between(&self, from: &Self, to: &Self) -> Option<f64> {
        let ways = [
            (from.x, to.x, self.x),
            (from.y, to.y, self.y),
            (from.width, to.width, self.width),
        ];
        let longest = |one: &&(f64, f64, f64), other: &&(f64, f64, f64)| {
            (one.1 - one.0).abs().total_cmp(&(other.1 - other.0).abs())
        };
        let (start, end, now) = ways.iter().max_by(longest)?;
        let share = (now - start) / (end - start);
        let is_inside = (0.0..=1.0).contains(&share);
        (is_inside && from.towards(to, share).is_near(self)).then_some(share)
    }
}

/// A clip on one of the canvases.
struct Shown<'a> {
    item: &'a Item,
    media: Option<&'a Media>,
    canvas: &'a Canvas,
}

impl Shown<'_> {
    fn at(&self, frame: f64) -> Place {
        Place::of(&item_box(self.item, self.media, self.canvas, frame))
    }

    fn resting(&self) -> ClipBox {
        let still = Item {
            keys: None,
            ..self.item.clone()
        };
        item_box(&still, self.media, self.canvas, 0.0)
    }
}

/// `back` is the item as it is now, fitted to the canvas that it was made for. None when it was
/// changed in what the new shape gave it.
pub(super) fn mended(
    stage: &Stage,
    item: &Item,
    made: &MadeFor,
    (back, before): (&Item, &Canvas),
) -> Option<Item> {
    let gave = made.gave.as_ref()?;
    let now = item.to_value();
    let mut fields = Object::new();
    for (name, was) in &made.was {
        let (given, now) = (gave.get(name)?, now.get(name));
        let field = match name.as_str() {
            _ if now.unwrap_or_default() == given => was.clone(),
            "keys" => continue,
            _ => merged(was.as_object(), given.as_object(), now?.as_object()?, name)?.into(),
        };
        fields.insert(name.clone(), field);
    }
    let given = with_fields(item, gave)?;
    let was = with_fields(item, &made.was)?;
    if keys_of(item) == keys_of(&given) || keys_of(item).is_empty() {
        return with_fields(item, &fields);
    }
    if item.item_type != ItemType::Clip {
        return None;
    }
    let clip = stage.clips.iter().find(|clip| clip.item.id == item.id)?;
    let media = clip.media.as_deref();
    let canvas = &stage.project.canvas;
    let on = |item, canvas| Shown {
        item,
        media,
        canvas,
    };
    let still = with_fields(item, &fields)?;
    let ways = Ways::new(&on(&given, canvas), &on(&was, before));
    let keys = ways.keys(&on(item, canvas), &on(back, before), &on(&still, before))?;
    fields.extend([keys_field(keys)]);
    with_fields(item, &fields)
}

/// What was, with what somebody changed since. None when that is a part of the new shape.
fn merged(
    was: Option<&Object>,
    given: Option<&Object>,
    now: &Object,
    name: &str,
) -> Option<Object> {
    let value = |fields: Option<&Object>, key: &str| fields.and_then(|it| it.get(key)).cloned();
    let mut all = was.cloned().unwrap_or_default();
    let mut keys: Vec<&String> = given.into_iter().flat_map(Object::keys).collect();
    keys.extend(now.keys());
    for key in keys {
        let (before, given) = (value(was, key), value(given, key));
        let now = now.get(key).cloned();
        if now == given {
            continue;
        }
        let is_place = name == "transform" && PLACE.contains(&key.as_str());
        if is_place || before != given {
            return None;
        }
        match now {
            Some(now) => all.insert(key.clone(), now),
            None => all.shift_remove(key),
        };
    }
    Some(all)
}

/// Where the picture was in place of where it was put, in the order of its keys. The rest is last.
struct Ways {
    moves: Vec<(Place, Place)>,
    rest: (Place, Place),
}

impl Ways {
    fn new(given: &Shown, was: &Shown) -> Self {
        let frames = keys_of(given.item).iter().map(|key| key.frame);
        Self {
            moves: frames.map(|at| (given.at(at), was.at(at))).collect(),
            rest: (Place::of(&given.resting()), Place::of(&was.resting())),
        }
    }

    fn before(&self, now: &Place) -> Option<Place> {
        let mut known = self.moves.iter().chain([&self.rest]);
        if let Some((_, was)) = known.find(|(given, _)| given.is_near(now)) {
            return Some(*was);
        }
        let mut pairs = self.moves.windows(2);
        pairs.find_map(|pair| {
            let share = now.between(&pair[0].0, &pair[1].0)?;
            Some(pair[0].1.towards(&pair[1].1, share))
        })
    }

    /// The keys of a clip on the canvas before. `back` has them as a new shape fits them.
    fn keys(&self, now: &Shown, back: &Shown, still: &Shown) -> Option<Vec<Keyframe>> {
        let rest = still.resting();
        let own = rest.own();
        let natural = rest.content.w / rest.scale;
        let others = keys_of(back.item);
        if others.len() != keys_of(now.item).len() {
            return None;
        }
        let keys = keys_of(now.item).iter().zip(others).map(|(key, back_key)| {
            let known = self.before(&now.at(key.frame));
            let place = known.unwrap_or_else(|| back.at(key.frame));
            let mut key = back_key.clone();
            let values = [
                (KeyProperty::X, hundredths(place.x - own.w / 2.0)),
                (KeyProperty::Y, hundredths(place.y - own.h / 2.0)),
                (KeyProperty::Scale, ten_thousandths(place.width / natural)),
            ];
            for (property, value) in values {
                if property.of(&key).is_some() {
                    property.set(&mut key, value);
                }
            }
            key
        });
        Some(keys.collect())
    }
}

fn hundredths(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn ten_thousandths(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

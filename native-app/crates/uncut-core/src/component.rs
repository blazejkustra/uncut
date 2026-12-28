//! The box of a drawn component.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::Value;
use uncut_model::{Canvas, Frame, Item, ItemType, Object, Transform};

pub use crate::builtin::DRAWN_COMPONENTS;
use crate::clip_box::{ClipBox, Size};

/// The component of a full-frame background.
pub const SOLID: &str = "component.solid";

/// The shorter side of the canvas that sizes in manifests are meant for.
const DESIGN_SIDE: f64 = 1080.0;
pub(crate) const END_CARD: &str = "component.end-card";
const STICKER: &str = "component.sticker";
const DEFAULT_DEVICE: &str = "phone";

enum NaturalSize {
    Canvas,
    Fixed(Size),
    /// Of the frame of each device.
    Devices(HashMap<&'static str, Size>),
}

static NATURAL_SIZES: LazyLock<HashMap<&str, NaturalSize>> = LazyLock::new(|| {
    let sizes = DRAWN_COMPONENTS.iter().map(|manifest| {
        let id = manifest["id"].as_str().unwrap_or_default();
        (id, natural_size_in(&manifest["component"]))
    });
    sizes.collect()
});

fn natural_size_in(component: &'static Value) -> NaturalSize {
    if component["fullFrame"] == true {
        return NaturalSize::Canvas;
    }
    if let Some(screens) = component["screens"].as_object() {
        let frames = screens
            .iter()
            .map(|(device, screen)| (device.as_str(), size_in(&screen["size"])));
        return NaturalSize::Devices(frames.collect());
    }
    NaturalSize::Fixed(size_in(&component["size"]))
}

fn size_in(size: &Value) -> Size {
    let length = |key: &str| size[key].as_f64().unwrap_or_default();
    Size {
        width: length("width"),
        height: length("height"),
    }
}

/// The marks among the drawn stickers: they stretch around or under something, so each has its own
/// shape.
fn sticker_mark_size(art: &str) -> Option<Size> {
    let (width, height) = match art {
        "circle-hand" | "box-hand" => (560.0, 300.0),
        "highlight" => (560.0, 120.0),
        "underline-double" => (560.0, 110.0),
        "underline" | "strike" | "squiggle" => (560.0, 80.0),
        "cross-out" => (420.0, 240.0),
        _ => return None,
    };
    Some(Size { width, height })
}

/// Whether a sticker goes around or under something.
pub(crate) fn is_mark(props: &Object) -> bool {
    let art = props.get("art").and_then(Value::as_str);
    art.and_then(sticker_mark_size).is_some()
}

/// The box a component gets without a width and a height, in canvas pixels. None when Uncut has no
/// drawing for it.
pub fn natural_size(component: &str, props: Option<&Object>, canvas: &Canvas) -> Option<Size> {
    let prop = |key: &str| props?.get(key)?.as_str();
    let size = match NATURAL_SIZES.get(component)? {
        NaturalSize::Canvas => return Some(Size::of_canvas(canvas)),
        NaturalSize::Devices(frames) => {
            let device = prop("device").and_then(|device| frames.get(device));
            *device.or_else(|| frames.get(DEFAULT_DEVICE))?
        }
        NaturalSize::Fixed(size) if component == STICKER => {
            prop("art").and_then(sticker_mark_size).unwrap_or(*size)
        }
        NaturalSize::Fixed(size) => *size,
    };
    let scale = f64::min(canvas.width, canvas.height) / DESIGN_SIDE;
    Some(Size {
        width: size.width * scale,
        height: size.height * scale,
    })
}

/// How large the things on an end card are where they would be small without a number: on a canvas
/// that is less wide than the card was drawn for, against its shorter side.
pub fn usual_scale(component: &str, canvas: &Canvas) -> Option<f64> {
    let is_narrow = canvas.width * 9.0 < canvas.height * 16.0 - 1.0;
    let is_tall = canvas.height > canvas.width;
    (component == END_CARD && is_narrow).then_some(if is_tall { 1.25 } else { 1.0 })
}

/// Whether an item is a component Uncut has a drawing for.
pub fn is_drawn(item: &Item) -> bool {
    let component = item.component.as_deref();
    item.item_type == ItemType::Component
        && component.is_some_and(|component| NATURAL_SIZES.contains_key(component))
}

/// Whether a component shows words of its own, as an end card does.
pub fn has_words(item: &Item) -> bool {
    let id = item.component.as_deref();
    let mut manifests = DRAWN_COMPONENTS.iter();
    let Some(manifest) = manifests.find(|manifest| manifest["id"].as_str() == id) else {
        return false;
    };
    let shows = |(key, rule): (&String, &Value)| {
        let is_colour = rule["x-control"] == "color";
        let own = item.props.as_ref().and_then(|props| props.get(key));
        let now = own.unwrap_or(&manifest["component"]["defaults"][key]);
        let words = now.as_str().unwrap_or_default().trim();
        rule["type"] == "string" && !is_colour && rule.get("enum").is_none() && !words.is_empty()
    };
    let rules = manifest["params"]["properties"].as_object();
    item.item_type == ItemType::Component && rules.into_iter().flatten().any(shows)
}

/// The box of a drawn component at `local` frames from its start.
pub fn component_box(item: &Item, canvas: &Canvas, local: Frame) -> Option<ClipBox> {
    if item.item_type != ItemType::Component {
        return None;
    }
    let size = natural_size(item.component.as_deref()?, item.props.as_ref(), canvas)?;
    let transform = item.transform.clone().unwrap_or(Transform::new());
    let is_sized = [transform.w, transform.h]
        .iter()
        .any(|length| length.is_some_and(|length| length > 0.0));
    let transform = if is_sized {
        transform
    } else {
        Transform {
            w: Some(size.width),
            h: Some(size.height),
            ..transform
        }
    };
    let keys = item.keys.as_deref();
    Some(ClipBox::at(&transform, keys, canvas, Some(size), local))
}

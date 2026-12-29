//! What the effects of the clips on screen draw, kept while nothing changes them: a colour table takes
//! milliseconds to make.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use uncut_core::Visual;
use uncut_core::clip_box::Size;
use uncut_core::effects::{ClipEffects, clip_effects};
use uncut_model::shader::{SHADER_EFFECT, shader_problems};
use uncut_model::{Id, Item, ItemType, Project, ProjectLut};
use uncut_render::ShaderUse;

/// Clips to remember. A picture shows far fewer.
const MOST: usize = 256;

#[derive(Default)]
pub struct Treatments {
    luts: Vec<Arc<ProjectLut>>,
    known: HashMap<Id, Known>,
}

struct Known {
    item: Arc<Item>,
    treatment: Treatment,
}

#[derive(Clone, Default)]
pub struct Treatment {
    pub effects: Option<Arc<ClipEffects>>,
    pub shaders: Vec<ShaderUse>,
}

impl Treatments {
    /// Forgets what was made with other colour tables of the project.
    pub fn begin(&mut self, project: &Project) {
        let luts = project.luts.as_deref().unwrap_or_default();
        let is_same = self.luts.len() == luts.len()
            && self
                .luts
                .iter()
                .zip(luts)
                .all(|(own, other)| Arc::ptr_eq(own, other));
        if !is_same {
            self.luts = luts.to_vec();
            self.known.clear();
        }
        if self.known.len() > MOST {
            self.known.clear();
        }
    }

    /// The treatment at the moment of `visual`, its mask where its keys have it.
    pub fn of(&mut self, visual: &Visual, project: &Project) -> Treatment {
        let item = &visual.item;
        if item.item_type != ItemType::Clip || item.effects.is_none() {
            return Treatment::default();
        }
        let treatment = self.resting(item, project);
        Treatment {
            effects: treatment
                .effects
                .map(|effects| moved(effects, visual, project)),
            ..treatment
        }
    }

    fn resting(&mut self, item: &Arc<Item>, project: &Project) -> Treatment {
        if let Some(known) = self.known.get_mut(&item.id) {
            let is_same = Arc::ptr_eq(&known.item, item)
                || (known.item.effects == item.effects && known.item.media == item.media);
            if is_same {
                known.item = Arc::clone(item);
                return known.treatment.clone();
            }
        }
        let treatment = Treatment {
            effects: clip_effects(item, project).map(Arc::new),
            shaders: shader_of(item).into_iter().collect(),
        };
        let known = Known {
            item: Arc::clone(item),
            treatment: treatment.clone(),
        };
        self.known.insert(item.id.clone(), known);
        treatment
    }
}

fn moved(effects: Arc<ClipEffects>, visual: &Visual, project: &Project) -> Arc<ClipEffects> {
    let (Some(mask), Some(clip_box)) = (&effects.mask, &visual.clip_box) else {
        return effects;
    };
    let own = clip_box.own();
    let area = Size {
        width: own.w,
        height: own.h,
    };
    let keys = visual.item.keys.as_deref();
    let now = mask.at(keys, visual.local, area, project.canvas.fps);
    let now = now.grown(clip_box.grown);
    if now == *mask {
        return effects;
    }
    Arc::new(ClipEffects {
        mask: Some(now),
        ..ClipEffects::clone(&effects)
    })
}

/// The first WGSL effect of a clip that isn't off, unless something is wrong with it.
fn shader_of(item: &Item) -> Option<ShaderUse> {
    let mut entries = item.effects.iter().flatten();
    let entry =
        entries.find(|entry| entry.module == SHADER_EFFECT && entry.bypass != Some(true))?;
    let params = entry.params.as_ref()?;
    let wgsl = params.get("wgsl")?.as_str()?;
    let fields = params.get("fields")?.as_array()?;
    if !shader_problems(fields, wgsl).is_empty() {
        return None;
    }
    let given = params.get("values");
    let numbers = fields.iter().map(|field| {
        let key = field["key"].as_str().unwrap_or_default();
        numbers_of(field, given.and_then(|values| values.get(key)))
    });
    Some(ShaderUse {
        wgsl: wgsl.into(),
        params: numbers.collect(),
    })
}

/// A value as WGSL takes it. One that is missing or of another type gives the default.
fn numbers_of(field: &Value, given: Option<&Value>) -> [f32; 4] {
    let default = &field["default"];
    match field["type"].as_str() {
        Some("number") => {
            let limit = |key: &str, none: f64| field[key].as_f64().unwrap_or(none);
            let own = given.and_then(Value::as_f64);
            let value = own.map(|value| {
                value
                    .max(limit("min", f64::NEG_INFINITY))
                    .min(limit("max", f64::INFINITY))
            });
            single(value.or(default.as_f64()).unwrap_or_default())
        }
        Some("color") => given
            .and_then(colour_of)
            .or_else(|| colour_of(default))
            .unwrap_or_default(),
        _ => {
            let is_on = given.and_then(Value::as_bool).or(default.as_bool());
            single(f64::from(u8::from(is_on.unwrap_or_default())))
        }
    }
}

fn single(value: f64) -> [f32; 4] {
    [value as f32, 0.0, 0.0, 0.0]
}

fn colour_of(value: &Value) -> Option<[f32; 4]> {
    let digits = value.as_str()?.strip_prefix('#')?;
    let is_colour = digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    let number = u32::from_str_radix(digits, 16).ok().filter(|_| is_colour)?;
    let [_, red, green, blue] = number.to_be_bytes().map(|level| f32::from(level) / 255.0);
    Some([red, green, blue, 0.0])
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_core::Timeline;
    use uncut_model::JsonField;

    use super::*;

    fn timeline(effects: Value, keys: Value) -> Timeline {
        let clip = json!({
            "id": "clip", "type": "clip", "media": "film", "in": 0, "duration": 60,
            "effects": effects, "keys": keys,
        });
        let project = json!({
            "format": "uncut/0",
            "name": "Treatments",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{
                "id": "film", "kind": "video", "name": "Film", "path": "film.mp4",
                "probe": { "frames": 900, "width": 1920, "height": 1080 },
            }],
            "tracks": [
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [clip] },
            ],
        });
        Timeline::new(&Arc::new(Project::from_value(project).expect("a project")))
    }

    fn at(treatments: &mut Treatments, timeline: &Timeline, frame: f64) -> Treatment {
        let visuals = timeline.visuals_at(frame);
        treatments.begin(timeline.project());
        treatments.of(&visuals[0], timeline.project())
    }

    #[test]
    fn effects_are_made_once() {
        let look = json!([{ "module": "effect.look", "params": { "look": "warm" } }]);
        let mut treatments = Treatments::default();
        let film = timeline(look.clone(), json!([]));
        let first = at(&mut treatments, &film, 3.0).effects.expect("effects");
        let later = at(&mut treatments, &film, 30.0).effects.expect("effects");
        assert!(Arc::ptr_eq(&first, &later));
        let again = timeline(look, json!([]));
        let again = at(&mut treatments, &again, 3.0).effects.expect("effects");
        assert!(Arc::ptr_eq(&first, &again));
        let other = json!([{ "module": "effect.look", "params": { "look": "cool" } }]);
        let other = at(&mut treatments, &timeline(other, json!([])), 3.0);
        assert_ne!(other.effects.expect("effects").colour, first.colour);
    }

    #[test]
    fn a_mask_follows_its_keys_and_fills_the_box_without_a_size() {
        let mask = json!([{ "module": "effect.mask", "params": { "w": 300 } }]);
        let keys =
            json!([{ "frame": 0, "maskX": 0, "ease": "linear" }, { "frame": 10, "maskX": 100 }]);
        let film = timeline(mask, keys);
        let treatment = at(&mut Treatments::default(), &film, 5.0);
        let mask = treatment.effects.expect("effects").mask.expect("a mask");
        assert_eq!((mask.x, mask.w, mask.h), (50.0, 300.0, 1080.0));
    }

    #[test]
    fn a_shader_brings_its_values_in_the_order_of_its_fields() {
        let wgsl = "struct Params { much: f32, tint: vec3f, flip: f32 }\n\
            fn effect(uv: vec2f, t: f32, size: vec2f, p: Params) -> vec4f { return frame(uv); }";
        let fields = json!([
            { "key": "much", "label": "Much", "type": "number", "min": 0, "max": 1, "default": 0.5 },
            { "key": "tint", "label": "Tint", "type": "color", "default": "#ff0000" },
            { "key": "flip", "label": "Flip", "type": "bool", "default": true },
        ]);
        let shader = |bypass: bool, wgsl: &str| {
            json!([{ "module": "effect.shader", "bypass": bypass, "params": {
                "shader": "project.tint", "name": "Tint", "wgsl": wgsl, "fields": fields,
                "values": { "much": 7, "tint": "blue" },
            } }])
        };
        let shaders = |effects| {
            at(
                &mut Treatments::default(),
                &timeline(effects, json!([])),
                0.0,
            )
            .shaders
        };
        let used = shaders(shader(false, wgsl));
        assert_eq!(
            used[0].params,
            [
                [1.0, 0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0]
            ]
        );
        assert!(shaders(shader(true, wgsl)).is_empty());
        assert!(shaders(shader(false, "fn effect() {}")).is_empty());
    }
}

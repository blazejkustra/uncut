//! The WGSL effects of a clip. They see its whole picture, before it is cut to its box.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use uncut_scene::kurbo::Rect;

use crate::cover::Cover;
use crate::footage::{self, Footage};
use crate::painter::{Region, region};
use crate::passes::{Before, Blend, Draw, Program};
use crate::plan::ShaderUse;
use crate::programs::{self, Field};
use crate::textures::{Sheet, WORKING};
use crate::workshop::Workshop;

/// The longest side of a picture that an effect reads.
const MOST_SIDE: f64 = 8192.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Values {
    /// What the pixels of the target are multiplied with and moved by to get to the picture, 0 to 1.
    place: [f32; 4],
    size: [f32; 2],
    seconds: f32,
    rest: f32,
    params: [f32; programs::EFFECT_FLOATS],
}

/// The effects seen so far. One that can't be used isn't tried again.
#[derive(Default)]
pub(crate) struct Effects(HashMap<u64, Option<Arc<Effect>>>);

struct Effect {
    program: Program,
    fields: Vec<Field>,
}

/// A clip's picture and how its effects see it.
pub(crate) struct Scene<'a> {
    pub footage: &'a Footage,
    pub shaders: &'a [ShaderUse],
    pub seconds: f64,
    /// Where the whole picture lands, in the pixels of the target.
    pub content: Rect,
    /// The same in canvas pixels, which effects count in, so that they look alike at every size.
    pub size: [f64; 2],
    /// What of it is wanted.
    pub seen: Rect,
}

impl Effects {
    /// `None` when there is nothing to do or none of the effects can be used.
    pub fn draw(&mut self, shop: &mut Workshop, scene: &Scene) -> Option<Region> {
        let mut uses = Vec::with_capacity(scene.shaders.len());
        for shader in scene.shaders {
            uses.extend(
                self.known(shop, &shader.wgsl)
                    .map(|effect| (effect, shader)),
            );
        }
        let (last, before) = uses.split_last()?;
        let mut picture = plain(shop, scene);
        let whole = Rect::new(
            0.0,
            0.0,
            f64::from(picture.size.0),
            f64::from(picture.size.1),
        );
        for one in before {
            let next = Region {
                sheet: shop.lend(picture.size),
                corner: (0.0, 0.0),
            };
            pass(shop, scene, one, (&picture, whole), &next);
            picture = next.sheet;
        }
        let region = region(shop, scene.seen, scene.seen)?;
        pass(shop, scene, last, (&picture, scene.content), &region);
        Some(region)
    }

    fn known(&mut self, shop: &mut Workshop, wgsl: &str) -> Option<Arc<Effect>> {
        let mut hasher = DefaultHasher::new();
        ("effect", wgsl).hash(&mut hasher);
        let digest = hasher.finish();
        let entry = self.0.entry(digest).or_insert_with(|| {
            let checked = programs::effect_module(wgsl).ok()?;
            let program = shop.passes.learn(digest, || Ok(checked.module)).ok()?;
            Some(Arc::new(Effect {
                program,
                fields: checked.fields,
            }))
        });
        entry.clone()
    }
}

/// The picture without effects, as large as it is shown.
fn plain(shop: &mut Workshop, scene: &Scene) -> Sheet {
    let (width, height) = (scene.content.width(), scene.content.height());
    let shrink = (MOST_SIDE / width.max(height)).min(1.0);
    let size = [width, height].map(|side| (side * shrink).round().max(1.0));
    let sheet = shop.lend((size[0] as u32, size[1] as u32));
    let area = Rect::new(0.0, 0.0, size[0], size[1]);
    let place = footage::Place {
        to: &sheet.view,
        area: [0, 0, sheet.size.0, sheet.size.1],
        corner: (0.0, 0.0),
        before: Before::EMPTY,
        content: area,
        cover: Cover::of(area, 1.0),
    };
    footage::draw(shop, scene.footage, &place);
    sheet
}

/// `content` is where the picture lies in the pixels that `to` stands for.
fn pass(
    shop: &mut Workshop,
    scene: &Scene,
    (effect, shader): &(Arc<Effect>, &ShaderUse),
    (picture, content): (&Sheet, Rect),
    to: &Region,
) {
    let (across, down) = (1.0 / content.width(), 1.0 / content.height());
    let mut values = Values {
        place: [
            across as f32,
            down as f32,
            ((to.corner.0 - content.x0) * across) as f32,
            ((to.corner.1 - content.y0) * down) as f32,
        ],
        size: scene.size.map(|side| side as f32),
        seconds: scene.seconds as f32,
        ..Values::zeroed()
    };
    for (field, param) in effect.fields.iter().zip(&shader.params) {
        values.params[field.at..][..field.count].copy_from_slice(&param[..field.count]);
    }
    let (width, height) = to.sheet.size;
    shop.draw(&Draw {
        program: effect.program,
        values: &values,
        pictures: &[&picture.view],
        volume: None,
        to: &to.sheet.view,
        format: WORKING,
        area: [0, 0, width, height],
        before: Before::EMPTY,
        blend: Blend::Replace,
    });
}

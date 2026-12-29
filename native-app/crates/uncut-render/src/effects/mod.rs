//! Clips with everything their effects do, laid on the canvas in as few draws as they allow.

mod finish;
mod grades;
mod plate;
mod recipe;
mod seen;

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use uncut_core::clip_box::Size;
use uncut_core::effects::{BlendMode, ClipEffects, grain_frame};
use uncut_media::Frame;
use uncut_scene::BLUR_REACH;
use uncut_scene::kurbo::Rect;
use wgpu::TextureView;

use crate::cover::Cover;
use crate::footage::{self, Footage, Look};
use crate::ground::{Ground, Shown, lay_region, pixels_of, whole};
use crate::painter::{Region, region};
use crate::passes::{Area, Before, Blend, Draw, Program};
use crate::shaded;
use crate::textures::{Textures, WORKING};
use crate::workshop::Workshop;
use crate::{Layer, ShaderUse};

pub(crate) use finish::Finish;
use finish::{Mix, is_dressed};
use grades::Grades;
use plate::{Onto, Plate};
use recipe::Recipe;
use seen::SeenNow;
pub(crate) use seen::seen_in;

/// Pixels of a picture at its own size that a larger or smaller one reads beside its edges.
const RESIZE_REACH: f64 = 4.0;
/// Pixels by which a zoomed picture is as good as one that isn't.
const SAME_SIZE: f64 = 1e-3;

/// A clip on a picture of the canvas.
pub(crate) struct Clip<'a> {
    pub footage: Footage,
    pub frame: &'a Arc<Frame>,
    pub layer: &'a Layer,
    pub shown: Shown,
}

/// One per compositor.
#[derive(Default)]
pub(crate) struct Clips {
    shaders: shaded::Effects,
    grades: Grades,
    kept: HashMap<String, Kept>,
}

/// The plate of an item as the last picture showed it.
struct Kept {
    /// Keeps the frame's address from being used for another one, not its pixels.
    frame: Weak<Frame>,
    recipe: Recipe,
    seen: SeenNow,
    shaders: Vec<ShaderUse>,
    seconds: f64,
    size: (f64, f64),
    wanted: Rect,
    plate: Plate,
    is_used: bool,
}

/// What a clip's effects leave to be laid down.
enum Picture {
    Footage {
        footage: Footage,
        recipe: Recipe,
        /// Where the whole of it lands, in pixels of the canvas texture.
        content: Rect,
    },
    Plate(Plate),
}

/// Where a part of a clip is laid down.
struct Place<'a> {
    to: &'a TextureView,
    area: Area,
    corner: (f64, f64),
    before: Before,
    cover: Cover,
}

/// The picture and what lies on it, together unless the picture is mixed with what is beneath.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Both,
    Picture,
    Overlay,
}

impl Clips {
    pub fn begin(&mut self) {
        self.grades.begin();
        for kept in self.kept.values_mut() {
            kept.is_used = false;
        }
    }

    pub fn forget_unused(&mut self, textures: &mut Textures) {
        self.kept.retain(|_, kept| {
            if !kept.is_used {
                give_back(textures, &kept.plate);
            }
            kept.is_used
        });
    }

    pub fn clear(&mut self) {
        self.grades.clear();
        self.kept.clear();
    }

    pub fn lay(&mut self, shop: &mut Workshop, clip: &Clip, ground: &mut Ground) {
        let layer = clip.layer;
        let Some(effects) = layer.effects.as_deref() else {
            self.lay_plain(shop, clip, ground);
            return;
        };
        let picture = self.picture(shop, clip, effects, ground.scale);
        let is_mixed = effects.blend != BlendMode::Normal && ground.is_opaque;
        // Each fades on its own, which one blur over both couldn't tell apart afterwards.
        let is_apart = is_mixed || layer.cut.blur > 0.0;
        let parts: &[Part] = match (is_apart, is_dressed(effects)) {
            (false, _) => &[Part::Both],
            (true, false) => &[Part::Picture],
            (true, true) => &[Part::Picture, Part::Overlay],
        };
        for part in parts {
            let laid = Laid {
                clip,
                effects,
                picture: &picture,
                part: *part,
            };
            self.lay_part(shop, &laid, ground);
        }
    }

    /// Footage that at most a shader has changed.
    fn lay_plain(&mut self, shop: &mut Workshop, clip: &Clip, ground: &mut Ground) {
        let shown = &clip.shown;
        let sigma = clip.layer.cut.blur * ground.scale.1;
        let (own, shaded) = self.plain(shop, clip, ground.scale);
        let draw = |shop: &mut Workshop, to: &Region, area, before, cover: Cover| {
            if let Some(shaded) = &shaded {
                crate::ground::lay_into(shop, to, shaded, cover, (before, Blend::Over));
                return;
            }
            let place = footage::Place {
                to: &to.sheet.view,
                area,
                corner: to.corner,
                before,
                content: shown.content,
                cover,
            };
            footage::draw(shop, &own, &place);
        };
        if sigma <= 0.0 {
            let Some(area) = pixels_of(shown.seen, ground.area()) else {
                return;
            };
            let cover = clip.cover(ground);
            draw(shop, &ground.as_region(), area, ground.before, cover);
            ground.before = Before::Keep;
            return;
        }
        let Some(sharp) = clip.room_to_blur(shop, ground, sigma) else {
            return;
        };
        let area = whole(&sharp.sheet);
        draw(shop, &sharp, area, Before::EMPTY, clip.solid_cover());
        let soft = blurred(shop, sharp, sigma);
        lay_region(shop, ground, &soft, clip.cover(ground));
    }

    fn lay_part(&mut self, shop: &mut Workshop, laid: &Laid, ground: &mut Ground) {
        let clip = laid.clip;
        let sigma = clip.layer.cut.blur * ground.scale.1;
        let mix = Mixing::of(laid.effects.blend, laid.part);
        let finish = laid.finish(ground);
        if sigma <= 0.0 {
            let Some(area) = pixels_of(clip.shown.seen, ground.area()) else {
                return;
            };
            let to = ground.as_region();
            let beneath = mix.beneath(shop, ground, area);
            let place = Place {
                to: &to.sheet.view,
                area,
                corner: to.corner,
                before: ground.before,
                cover: clip.cover(ground),
            };
            let finish = mix.finish(finish, beneath.as_ref());
            self.draw(shop, laid, &place, finish, (beneath.as_ref(), mix.blend()));
            ground.before = Before::Keep;
            return;
        }
        let Some(sharp) = clip.room_to_blur(shop, ground, sigma) else {
            return;
        };
        let place = Place {
            to: &sharp.sheet.view,
            area: whole(&sharp.sheet),
            corner: sharp.corner,
            before: Before::EMPTY,
            cover: clip.solid_cover(),
        };
        self.draw(shop, laid, &place, finish, (None, Blend::Over));
        let soft = blurred(shop, sharp, sigma);
        lay_mixed(shop, ground, soft, clip.cover(ground), mix);
    }

    fn draw(
        &mut self,
        shop: &mut Workshop,
        laid: &Laid,
        place: &Place,
        finish: Finish,
        (beneath, blend): (Option<&Region>, Blend),
    ) {
        let beside = beneath.map(|region| &region.sheet.view);
        if laid.part == Part::Overlay {
            overlay(shop, place, finish);
            return;
        }
        match laid.picture {
            Picture::Footage {
                footage,
                recipe,
                content,
            } => {
                let grades = self.table_of(shop, recipe);
                let look = Look {
                    is_mirrored: recipe.is_mirrored,
                    finish,
                    grades: grades.as_ref(),
                    beside,
                    blend,
                };
                footage::draw_with(shop, footage, &place.of_footage(*content), &look);
            }
            Picture::Plate(plate) => {
                let content = laid.clip.shown.content;
                let zoom = (
                    content.width() / plate.size.0,
                    content.height() / plate.size.1,
                );
                if is_same_size(content, plate.size) {
                    let onto = Onto {
                        to: place.to,
                        area: place.area,
                        before: place.before,
                        blend,
                        cover: place.cover.starting_at(place.corner),
                        finish,
                        shift: (place.corner.0 - content.x0, place.corner.1 - content.y0),
                        beside,
                    };
                    plate.lay(shop, &onto);
                    return;
                }
                let (footage, area) = plate.as_footage();
                let look = Look {
                    finish,
                    beside,
                    blend,
                    ..Look::plain()
                };
                let area = scaled(area, zoom) + content.origin().to_vec2();
                footage::draw_with(shop, &footage, &place.of_footage(area), &look);
            }
        }
    }

    fn table_of(&mut self, shop: &Workshop, recipe: &Recipe) -> Option<TextureView> {
        let table = recipe.table.as_ref()?;
        Some(self.grades.of(&shop.gpu, table))
    }

    /// The clip's picture with everything done that has to be done before it is laid down.
    fn picture(
        &mut self,
        shop: &mut Workshop,
        clip: &Clip,
        effects: &ClipEffects,
        scale: (f64, f64),
    ) -> Picture {
        let content = clip.shown.content;
        let drawn = clip.drawn_scale(effects, scale);
        let size = clip.own_size(scale, drawn);
        let zoom = (content.width() / size.0, content.height() / size.1);
        let own = Size {
            width: size.0,
            height: size.1,
        };
        let recipe = Recipe::of(effects, own, drawn.1, clip.layer.seconds);
        let is_zoomed = !is_same_size(content, size);
        // Steps are made in the picture's own pixels, and a zoom then smooths them.
        let is_stepped_first = is_zoomed && recipe.levels.is_some();
        if !recipe.looks_around() && !is_stepped_first {
            let place = scaled(recipe.place, zoom) + content.origin().to_vec2();
            return Picture::Footage {
                footage: self
                    .footage(shop, clip, (size, drawn))
                    .unwrap_or(clip.footage.clone()),
                recipe,
                content: place,
            };
        }
        let seen = clip.shown.seen - content.origin().to_vec2();
        let mut wanted = scaled(seen, (1.0 / zoom.0, 1.0 / zoom.1));
        if is_zoomed {
            wanted = wanted.inflate(RESIZE_REACH, RESIZE_REACH);
        }
        if let Some(kept) = self.kept_plate(clip, &recipe, (size, wanted)) {
            return Picture::Plate(kept);
        }
        let footage = self.footage(shop, clip, (size, drawn));
        let footage = footage.as_ref().unwrap_or(&clip.footage);
        let grades = self.table_of(shop, &recipe);
        let mut plate = Plate::new(shop, footage, &recipe, grades.as_ref(), (size, wanted));
        if is_zoomed {
            plate = plate.done(shop, wanted);
        }
        self.keep(shop, clip, recipe, (size, wanted), &plate);
        Picture::Plate(plate)
    }

    /// The footage of a clip without effects, and what its shaders made of it at the size it is shown.
    /// In a small viewer the footage has gone through them already.
    fn plain(
        &mut self,
        shop: &mut Workshop,
        clip: &Clip,
        scale: (f64, f64),
    ) -> (Footage, Option<Region>) {
        if scale.0 < 1.0 || scale.1 < 1.0 {
            let drawn = clip.drawn_scale(&ClipEffects::default(), scale);
            let own = clip.own_size(scale, drawn);
            let footage = self.footage(shop, clip, (own, drawn));
            return (footage.unwrap_or_else(|| clip.footage.clone()), None);
        }
        let content = clip.shown.content;
        let size = canvas_size(content, scale);
        let shaded = self.shaded(shop, clip, (content, size), clip.shown.seen);
        (clip.footage.clone(), shaded)
    }

    /// The whole picture as the clip's shaders leave it, at its own size. `None` without any.
    fn footage(
        &mut self,
        shop: &mut Workshop,
        clip: &Clip,
        ((width, height), scale): ((f64, f64), (f64, f64)),
    ) -> Option<Footage> {
        let own = Rect::new(0.0, 0.0, width, height);
        let shaded = self.shaded(shop, clip, (own, canvas_size(own, scale)), own)?;
        Some(Footage::of_sheet(&shaded.sheet))
    }

    fn shaded(
        &mut self,
        shop: &mut Workshop,
        clip: &Clip,
        (content, size): (Rect, [f64; 2]),
        seen: Rect,
    ) -> Option<Region> {
        let scene = shaded::Scene {
            footage: &clip.footage,
            shaders: &clip.layer.shaders,
            seconds: clip.layer.seconds,
            content,
            size,
            seen,
        };
        self.shaders.draw(shop, &scene)
    }

    fn kept_plate(
        &mut self,
        clip: &Clip,
        recipe: &Recipe,
        (size, wanted): ((f64, f64), Rect),
    ) -> Option<Plate> {
        let kept = self.kept.get_mut(&clip.layer.item)?;
        let is_same = std::ptr::eq(kept.frame.as_ptr(), Arc::as_ptr(clip.frame))
            && kept.size == size
            && kept.wanted == wanted
            && kept.recipe == *recipe
            && kept.seen == SeenNow::of(clip.layer)
            && kept.shaders == clip.layer.shaders
            && kept.seconds == clip.shader_seconds();
        kept.is_used = is_same;
        is_same.then(|| kept.plate.clone())
    }

    fn keep(
        &mut self,
        shop: &mut Workshop,
        clip: &Clip,
        recipe: Recipe,
        (size, wanted): ((f64, f64), Rect),
        plate: &Plate,
    ) {
        for sheet in plate.sheets() {
            shop.textures.keep(sheet);
        }
        let kept = Kept {
            frame: Arc::downgrade(clip.frame),
            recipe,
            seen: SeenNow::of(clip.layer),
            shaders: clip.layer.shaders.clone(),
            seconds: clip.shader_seconds(),
            size,
            wanted,
            plate: plate.clone(),
            is_used: true,
        };
        if let Some(old) = self.kept.insert(clip.layer.item.clone(), kept) {
            give_back(&mut shop.textures, &old.plate);
        }
    }
}

/// A part of a clip on its way to the canvas.
struct Laid<'a> {
    clip: &'a Clip<'a>,
    effects: &'a ClipEffects,
    picture: &'a Picture,
    part: Part,
}

impl Laid<'_> {
    fn finish(&self, ground: &Ground) -> Finish {
        let shown = &self.clip.shown;
        let mut finish = Finish::plain();
        if let Picture::Footage { recipe, .. } = self.picture {
            finish = recipe.graded(recipe.keyed(finish));
        }
        if let Some(mask) = &self.effects.mask {
            finish = finish.masked(mask, shown.frame, ground.scale);
        }
        if let Some(amount) = self.effects.grain.filter(|_| self.part != Part::Overlay) {
            let frame = grain_frame(self.clip.layer.local);
            finish = finish.grained(amount, frame, shown.seen, ground.sheet.size);
        }
        if self.part != Part::Picture && is_dressed(self.effects) {
            finish = finish.dressed(self.effects, shown.seen, ground.scale);
        }
        finish
    }
}

impl Clip<'_> {
    /// How many pixels per canvas pixel its picture is drawn with before it is laid down. Shaders and
    /// steps that count in pixels need them all, also when a small viewer shows fewer.
    fn drawn_scale(&self, effects: &ClipEffects, shown: (f64, f64)) -> (f64, f64) {
        if self.layer.shaders.is_empty() && !Recipe::counts_pixels(effects) {
            return shown;
        }
        (shown.0.max(1.0), shown.1.max(1.0))
    }

    /// The size its picture has before any zoom, in whole pixels, at the scale it is drawn with.
    fn own_size(&self, shown: (f64, f64), drawn: (f64, f64)) -> (f64, f64) {
        let content = self.shown.content;
        let zoom = self.layer.clip_box.map_or(1.0, |clip_box| clip_box.scale);
        let side = |length: f64, shrink: f64| {
            if shrink == 1.0 {
                return length;
            }
            (length / shrink).round().max(1.0)
        };
        (
            side(content.width(), zoom * shown.0 / drawn.0),
            side(content.height(), zoom * shown.1 / drawn.1),
        )
    }

    /// Shaders are the only step that moves on its own. Shaking moves the picture's place.
    fn shader_seconds(&self) -> f64 {
        if self.layer.shaders.is_empty() {
            return 0.0;
        }
        self.layer.seconds
    }

    fn cover(&self, ground: &Ground) -> Cover {
        let reveal = self.layer.cut.reveal;
        self.shown.cover().with_reveal(reveal, ground.sheet.size)
    }

    fn solid_cover(&self) -> Cover {
        let solid = Shown {
            opacity: 1.0,
            ..self.shown
        };
        solid.cover()
    }

    fn room_to_blur(&self, shop: &mut Workshop, ground: &Ground, sigma: f64) -> Option<Region> {
        let reach = BLUR_REACH * sigma;
        let wanted = self.shown.seen.inflate(reach, reach);
        region(shop, wanted, ground.area().inflate(reach, reach))
    }
}

impl Place<'_> {
    fn of_footage(&self, content: Rect) -> footage::Place<'_> {
        footage::Place {
            to: self.to,
            area: self.area,
            corner: self.corner,
            before: self.before,
            content,
            cover: self.cover,
        }
    }
}

/// How the colours of a part meet those beneath.
#[derive(Clone, Copy)]
enum Mixing {
    /// By the GPU itself.
    Blend(Blend),
    /// By the shader, which reads a copy.
    Copy(Mix),
}

impl Mixing {
    fn of(mode: BlendMode, part: Part) -> Self {
        if part != Part::Picture {
            return Self::Blend(Blend::Over);
        }
        match mode {
            BlendMode::Normal => Self::Blend(Blend::Over),
            BlendMode::Screen => Self::Blend(Blend::Screen),
            BlendMode::Multiply => Self::Blend(Blend::Multiply),
            BlendMode::Overlay => Self::Copy(Mix::Overlay),
            BlendMode::Add => Self::Copy(Mix::Add),
            BlendMode::Lighten => Self::Copy(Mix::Lighten),
            BlendMode::Darken => Self::Copy(Mix::Darken),
        }
    }

    fn blend(self) -> Blend {
        match self {
            Self::Blend(blend) => blend,
            Self::Copy(_) => Blend::Replace,
        }
    }

    fn beneath(self, shop: &mut Workshop, ground: &mut Ground, area: Area) -> Option<Region> {
        match self {
            Self::Blend(_) => None,
            Self::Copy(_) => Some(ground.copy(shop, area)),
        }
    }

    fn finish(self, finish: Finish, beneath: Option<&Region>) -> Finish {
        match (self, beneath) {
            (Self::Copy(mix), Some(beneath)) => finish.mixed(mix, beneath.corner),
            (Self::Blend(Blend::Over), _) => finish,
            _ => finish.clamped(),
        }
    }
}

/// A finished picture of a clip, mixed with what is beneath it as the clip asks.
pub(crate) fn lay_blended(
    shop: &mut Workshop,
    ground: &mut Ground,
    picture: Region,
    cover: Cover,
    mode: BlendMode,
) {
    let mode = if ground.is_opaque {
        mode
    } else {
        BlendMode::Normal
    };
    let mix = Mixing::of(mode, Part::Picture);
    lay_mixed(shop, ground, picture, cover, mix);
}

fn lay_mixed(shop: &mut Workshop, ground: &mut Ground, picture: Region, cover: Cover, mix: Mixing) {
    if matches!(mix, Mixing::Blend(Blend::Over)) {
        lay_region(shop, ground, &picture, cover);
        return;
    }
    let Some(area) = pixels_of(picture.area(), ground.area()) else {
        return;
    };
    let beneath = mix.beneath(shop, ground, area);
    let to = ground.sheet.clone();
    let size = (
        f64::from(picture.sheet.size.0),
        f64::from(picture.sheet.size.1),
    );
    let corner = picture.corner;
    let onto = Onto {
        to: &to.view,
        area,
        before: ground.before,
        blend: mix.blend(),
        cover,
        finish: mix.finish(Finish::plain(), beneath.as_ref()),
        shift: (-corner.0, -corner.1),
        beside: beneath.as_ref().map(|region| &region.sheet.view),
    };
    let own = Region {
        corner: (0.0, 0.0),
        ..picture
    };
    Plate::joined(own, size).lay(shop, &onto);
    ground.before = Before::Keep;
}

/// A vignette and bars alone.
fn overlay(shop: &mut Workshop, place: &Place, finish: Finish) {
    let values = plate::overlay_values(place.cover.starting_at(place.corner), finish);
    shop.draw(&Draw {
        program: Program::Overlaid,
        values: &values,
        pictures: &[],
        volume: None,
        to: place.to,
        format: WORKING,
        area: place.area,
        before: place.before,
        blend: Blend::Over,
    });
}

fn blurred(shop: &mut Workshop, sharp: Region, sigma: f64) -> Region {
    Region {
        sheet: shop.blurred(&sharp.sheet, sigma),
        ..sharp
    }
}

fn give_back(textures: &mut Textures, plate: &Plate) {
    for sheet in plate.sheets() {
        textures.give_back(sheet.clone());
    }
}

fn is_same_size(content: Rect, (width, height): (f64, f64)) -> bool {
    (content.width() - width).abs() < SAME_SIZE && (content.height() - height).abs() < SAME_SIZE
}

fn canvas_size(content: Rect, scale: (f64, f64)) -> [f64; 2] {
    [content.width() / scale.0, content.height() / scale.1]
}

fn scaled(rect: Rect, (across, down): (f64, f64)) -> Rect {
    Rect::new(
        rect.x0 * across,
        rect.y0 * down,
        rect.x1 * across,
        rect.y1 * down,
    )
}

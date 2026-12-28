//! Puts the layers of a plan on top of each other.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use uncut_core::effects::BlendMode;
use uncut_scene::kurbo::{Affine, Point, Rect, Vec2};
use uncut_scene::{DrawList, scale_of, turn};
use wgpu::{SubmissionIndex, TextureFormat, TextureUsages, TextureView};

use crate::baselines::on_whole_pixels;
use crate::colour::{rows_to_yuv, step_of};
use crate::cover::Cover;
use crate::effects::{Clip, Clips, lay_blended, seen_in};
pub(crate) use crate::ground::lay_into;
use crate::ground::{Ground, Shown, lay_region, pixels_of, round, solid};
use crate::painter::{Manner, Painter, Region, region};
use crate::passes::{Before, Blend, Draw, Program};
use crate::readback::Readback;
use crate::textures::Sheet;
use crate::turned::Turned;
use crate::workshop::Workshop;
use crate::{
    Content, FramePlan, FrameSet, Gpu, Layer, Picture, PlaneImporter, Planes, RenderError, Slot,
    Target,
};

/// How far beyond its box a text that is being uncovered may reach: to the left, up and down, as
/// shares of the box.
const UNCOVERED_LEFT: f64 = 0.05;
const UNCOVERED_ABOVE: f64 = 0.2;

/// One per thread that draws.
pub struct Compositor {
    shop: Workshop,
    painter: Painter,
    clips: Clips,
    kept: HashMap<String, Kept>,
}

/// The drawing of an item as the last picture showed it.
struct Kept {
    lists: Vec<u64>,
    manner: Manner,
    region: Option<Region>,
    is_used: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShowValues {
    rows: [[f32; 4]; 3],
    corner: [f32; 2],
    step: f32,
    is_straight: u32,
    row: u32,
    rest: [u32; 3],
}

impl Compositor {
    pub fn new(gpu: Arc<Gpu>, importer: Box<dyn PlaneImporter>) -> Result<Self, RenderError> {
        Ok(Self {
            painter: Painter::new(&gpu),
            shop: Workshop::new(gpu, importer),
            clips: Clips::default(),
            kept: HashMap::new(),
        })
    }

    pub fn gpu(&self) -> &Arc<Gpu> {
        &self.shop.gpu
    }

    #[cfg(test)]
    pub(crate) fn has_ready(&self, program: Program) -> bool {
        self.shop.passes.has_ready(program)
    }

    #[cfg(test)]
    pub(crate) fn has_ready_solids(&self) -> bool {
        self.painter.has_ready_solids()
    }

    /// Submits and returns. Never presents. Frames are held until the GPU is done with them.
    pub fn compose(
        &mut self,
        plan: &FramePlan,
        frames: &FrameSet,
        target: &Target,
    ) -> Result<SubmissionIndex, RenderError> {
        if target.format.is_srgb() {
            let message = "the compositor writes encoded values, so its target can't be sRGB";
            return Err(RenderError::Unsupported(message.to_owned()));
        }
        let size = (
            target.picture.w.round().max(1.0) as u32,
            target.picture.h.round().max(1.0) as u32,
        );
        self.submit(plan, frames, size, |shop, canvas| {
            show(shop, canvas, target);
        })
    }

    /// The same picture as encoder planes, BT.709 limited range for the YUV layouts.
    pub fn compose_planes(
        &mut self,
        plan: &FramePlan,
        frames: &FrameSet,
        planes: &Planes,
    ) -> Result<SubmissionIndex, RenderError> {
        self.submit(plan, frames, planes.size, |shop, canvas| {
            fill_planes(shop, canvas, planes);
        })
    }

    /// The same picture in memory. Blocks until the GPU is done.
    pub fn read_back(
        &mut self,
        plan: &FramePlan,
        frames: &FrameSet,
        size: (u32, u32),
    ) -> Result<Picture, RenderError> {
        let format = TextureFormat::Rgba8Unorm;
        let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
        let sheet = Sheet::new(&self.shop.gpu.device, size, format, usage);
        let gpu = Arc::clone(&self.shop.gpu);
        let readback = Readback::new(&gpu.device, size, 4);
        let drawn = self.submit(plan, frames, size, |shop, canvas| {
            let values = ShowValues {
                is_straight: 1,
                ..ShowValues::zeroed()
            };
            let to = (&sheet.view, size);
            write(shop, Program::Show, &values, canvas, to);
            readback.copy(&mut shop.encoder, &sheet.texture);
        })?;
        let rgba = readback.wait(&gpu, drawn)?;
        Ok(Picture { size, rgba })
    }

    /// Waits for the GPU, then lets go of frames and caches. Called when playback stops.
    pub fn settle(&mut self) {
        // A lost device reports itself at the next picture.
        let _ = self.shop.gpu.wait(None);
        self.kept.clear();
        self.clips.clear();
        self.painter.clear(&self.shop.gpu.device);
        self.shop.textures.clear();
        let gpu = Arc::clone(&self.shop.gpu);
        self.shop.imports.clear(&gpu);
        // What was just let go of is freed by the next look at the device.
        let _ = self.shop.gpu.wait(None);
    }

    fn submit(
        &mut self,
        plan: &FramePlan,
        frames: &FrameSet,
        size: (u32, u32),
        finish: impl FnOnce(&mut Workshop, &Sheet),
    ) -> Result<SubmissionIndex, RenderError> {
        self.shop.begin();
        let drawn = self.draw(plan, frames, size);
        if let Ok(canvas) = &drawn {
            finish(&mut self.shop, canvas);
        }
        // Commands that lead nowhere are submitted too, because vello counts on them.
        let submission = self.shop.submit();
        drawn.map(|_| submission)
    }

    fn draw(
        &mut self,
        plan: &FramePlan,
        frames: &FrameSet,
        size: (u32, u32),
    ) -> Result<Sheet, RenderError> {
        let mut ground = Ground {
            sheet: self.shop.lend(size),
            scale: (
                f64::from(size.0) / f64::from(plan.canvas.0),
                f64::from(size.1) / f64::from(plan.canvas.1),
            ),
            canvas: plan.canvas,
            before: Before::Clear(plan.background),
            is_opaque: plan.background[3] >= 1.0,
        };
        self.shop.gather_on(&ground.sheet);
        self.clips.begin();
        for kept in self.kept.values_mut() {
            kept.is_used = false;
        }
        for layer in &plan.layers {
            let opacity = layer.opacity * layer.motion.fade;
            if opacity > 0.0 {
                self.lay(layer, frames, &mut ground, opacity)?;
            }
        }
        ground.begin(&mut self.shop);
        self.forget_unused();
        Ok(ground.sheet)
    }

    fn forget_unused(&mut self) {
        let textures = &mut self.shop.textures;
        self.kept.retain(|_, kept| {
            if let Some(region) = kept.region.take_if(|_| !kept.is_used) {
                textures.give_back(region.sheet);
            }
            kept.is_used
        });
        self.clips.forget_unused(textures);
    }

    fn lay(
        &mut self,
        layer: &Layer,
        frames: &FrameSet,
        ground: &mut Ground,
        opacity: f64,
    ) -> Result<(), RenderError> {
        let Some(mut turned) = Turned::of(&mut self.shop, layer, ground) else {
            return self.lay_straight(layer, frames, ground, opacity);
        };
        self.lay_straight(&turned.layer, frames, &mut turned.room, opacity)?;
        turned.room.begin(&mut self.shop);
        if let Some(region) = turned.finish(&mut self.shop, ground) {
            let canvas = ground.moved_canvas(layer);
            let seen = canvas.map_or(region.area(), |canvas| region.area().intersect(canvas));
            let cover = Cover::of(seen, 1.0);
            let cover = cover.with_reveal(layer.cut.reveal, ground.sheet.size);
            let mode = layer.effects.as_ref().map(|effects| effects.blend);
            let mode = mode.unwrap_or(BlendMode::Normal);
            lay_blended(&mut self.shop, ground, region, cover, mode);
        }
        Ok(())
    }

    fn lay_straight(
        &mut self,
        layer: &Layer,
        frames: &FrameSet,
        ground: &mut Ground,
        opacity: f64,
    ) -> Result<(), RenderError> {
        let shown = Shown::of(layer, ground, opacity);
        let cover = shown
            .cover()
            .with_reveal(layer.cut.reveal, ground.sheet.size);
        let Some(area) = pixels_of(shown.seen, ground.area()) else {
            return Ok(());
        };
        match &layer.content {
            Content::Solid(colour) => {
                solid(&mut self.shop, ground, cover, *colour, area);
            }
            Content::Footage => {
                if let Some(frame) = frames.get(&layer.item, Slot::Picture) {
                    let footage = self.shop.import(frame)?;
                    let seen = seen_in(
                        &mut self.shop,
                        &footage,
                        layer,
                        shown.content,
                        ground.scale.1,
                    );
                    let toned = seen.or_else(|| footage.toned_for(&mut self.shop, shown.content));
                    let clip = Clip {
                        footage: toned.unwrap_or(footage),
                        frame,
                        layer,
                        shown,
                    };
                    self.clips.lay(&mut self.shop, &clip, ground);
                }
            }
            Content::Nodes(lists) => self.lay_nodes(layer, lists, frames, cover, ground)?,
        }
        Ok(())
    }

    fn lay_nodes(
        &mut self,
        layer: &Layer,
        lists: &[Arc<DrawList>],
        frames: &FrameSet,
        cover: Cover,
        ground: &mut Ground,
    ) -> Result<(), RenderError> {
        let Some(first) = lists.first() else {
            return Ok(());
        };
        let place = ground.place_moved_by(layer) * motion_of(layer, first);
        let blur = layer.motion.blur.unwrap_or(0.0) / 100.0 * f64::from(ground.canvas.1);
        let manner = Manner {
            base: place,
            sigma: blur * scale_of(place) + layer.cut.blur * ground.scale.1,
            most: ground.area(),
            grown: layer.motion.scale,
        };
        let mut cover = cover;
        if layer.motion.reveal < 1.0 {
            let own = place * first.frame.place;
            if own.determinant() == 0.0 {
                return Ok(());
            }
            cover = cover.with_uncovered(uncovered(first.frame.size, layer.motion.reveal), own);
        }
        if let Some(region) = self.drawing(&layer.item, lists, frames, &manner)? {
            lay_region(&mut self.shop, ground, &region, cover);
        }
        Ok(())
    }

    /// The lists drawn and averaged, or what the last picture kept of them.
    fn drawing(
        &mut self,
        item: &str,
        lists: &[Arc<DrawList>],
        frames: &FrameSet,
        manner: &Manner,
    ) -> Result<Option<Region>, RenderError> {
        let digests: Vec<u64> = lists.iter().map(|list| list.digest).collect();
        let kept = self.kept.get_mut(item);
        if let Some(kept) = kept.filter(|kept| kept.manner == *manner && kept.lists == digests) {
            kept.is_used = true;
            return Ok(kept.region.clone());
        }
        let region = self.averaged(item, lists, frames, manner)?;
        if lists.iter().any(|list| !list.pictures.is_empty()) {
            return Ok(region);
        }
        if let Some(region) = &region {
            self.shop.textures.keep(&region.sheet);
        }
        let kept = Kept {
            lists: digests,
            manner: *manner,
            region: region.clone(),
            is_used: true,
        };
        let old = self.kept.insert(item.to_owned(), kept);
        if let Some(region) = old.and_then(|old| old.region) {
            self.shop.textures.give_back(region.sheet);
        }
        Ok(region)
    }

    fn averaged(
        &mut self,
        item: &str,
        lists: &[Arc<DrawList>],
        frames: &FrameSet,
        manner: &Manner,
    ) -> Result<Option<Region>, RenderError> {
        let mut drawn = Vec::with_capacity(lists.len());
        for (sample, list) in lists.iter().enumerate() {
            let lookup = |picture: usize| {
                let slot = Slot::Node {
                    sample: sample as u16,
                    picture: picture as u16,
                };
                frames.get(item, slot)
            };
            let is_grown = manner.grown != 1.0;
            let grown = is_grown.then(|| on_whole_pixels(&list.commands, manner.base));
            let commands = grown.as_deref().unwrap_or(&list.commands);
            let painted = self
                .painter
                .paint(&mut self.shop, commands, &lookup, manner)?;
            drawn.extend(painted);
        }
        if lists.len() == 1 {
            return Ok(drawn.pop());
        }
        let areas = drawn.iter().map(Region::area);
        let Some(all) = areas.reduce(|all, one| all.union(one)) else {
            return Ok(None);
        };
        let Some(sum) = region(&mut self.shop, all, all) else {
            return Ok(None);
        };
        let cover = Cover::of(sum.area(), 1.0 / lists.len() as f64);
        let mut before = Before::EMPTY;
        for one in &drawn {
            lay_into(&mut self.shop, &sum, one, cover, (before, Blend::Add));
            before = Before::Keep;
        }
        Ok(Some(sum))
    }
}

/// The moves of an item turn and scale it about the middle of its box. Browsers then lay the corner of
/// that box on a whole canvas pixel first.
fn motion_of(layer: &Layer, list: &DrawList) -> Affine {
    let motion = &layer.motion;
    let turned = motion.rotate.unwrap_or(0.0);
    let [width, height] = list.frame.size;
    let middle = list.frame.place * Point::new(width / 2.0, height / 2.0);
    let middle = middle.to_vec2();
    let is_posed = motion.scale != 1.0 || turned != 0.0;
    let onto_pixels = if is_posed {
        let corner = (list.frame.place * Point::ORIGIN).to_vec2();
        Vec2::new(round(corner.x), round(corner.y)) - corner
    } else {
        Vec2::ZERO
    };
    Affine::translate(middle + onto_pixels + Vec2::new(motion.dx, motion.dy))
        * turn(turned)
        * Affine::scale(motion.scale)
        * Affine::translate(-middle)
}

fn uncovered([width, height]: [f64; 2], share: f64) -> Rect {
    Rect::new(
        -UNCOVERED_LEFT * width,
        -UNCOVERED_ABOVE * height,
        share * width,
        (1.0 + UNCOVERED_ABOVE) * height,
    )
}

fn show(shop: &mut Workshop, canvas: &Sheet, target: &Target) {
    let (x, y) = (target.picture.x.round(), target.picture.y.round());
    let seen = Rect::new(
        x,
        y,
        x + f64::from(canvas.size.0),
        y + f64::from(canvas.size.1),
    );
    let most = Rect::new(0.0, 0.0, target.size.0.into(), target.size.1.into());
    let values = ShowValues {
        corner: [x as f32, y as f32],
        ..ShowValues::zeroed()
    };
    shop.draw(&Draw {
        program: Program::Show,
        values: &values,
        pictures: &[&canvas.view],
        volume: None,
        to: target.view,
        format: target.format,
        area: pixels_of(seen, most).unwrap_or([0; 4]),
        before: Before::Clear(target.letterbox),
        blend: Blend::Replace,
    });
}

fn fill_planes(shop: &mut Workshop, canvas: &Sheet, planes: &Planes) {
    let rows = rows_to_yuv(planes.layout);
    let shapes = planes.layout.planes(planes.size);
    for (index, (view, shape)) in planes.views.iter().zip(&shapes).enumerate() {
        let values = ShowValues {
            rows: rows.unwrap_or_default(),
            step: step_of(planes.layout),
            is_straight: 1,
            row: index as u32,
            ..ShowValues::zeroed()
        };
        let program = match (rows, index) {
            (None, _) => Program::Show,
            (Some(_), 0) => Program::Luma,
            (Some(_), _) => Program::Chroma,
        };
        write(
            shop,
            program,
            &values,
            canvas,
            (view, (shape.width, shape.height)),
        );
    }
}

fn write(
    shop: &mut Workshop,
    program: Program,
    values: &ShowValues,
    canvas: &Sheet,
    (to, size): (&TextureView, (u32, u32)),
) {
    shop.draw(&Draw {
        program,
        values,
        pictures: &[&canvas.view],
        volume: None,
        to,
        format: to.texture().format(),
        area: [0, 0, size.0, size.1],
        before: Before::EMPTY,
        blend: Blend::Replace,
    });
}

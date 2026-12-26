//! Puts the layers of a plan on top of each other.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use uncut_core::clip_box::{self, ClipBox};
use uncut_model::Fit;
use uncut_scene::kurbo::{Affine, Rect, Size, Vec2};
use uncut_scene::{BLUR_REACH, DrawList, scale_of, turn};
use wgpu::{SubmissionIndex, TextureFormat, TextureUsages, TextureView};

use crate::colour::{rows_to_yuv, step_of};
use crate::cover::Cover;
use crate::footage::{self, Footage};
use crate::painter::{Manner, Painter, Region, region};
use crate::passes::{Area, Before, Blend, Draw, Program};
use crate::readback::Readback;
use crate::shaded::{self, Effects};
use crate::textures::{Sheet, WORKING};
use crate::workshop::Workshop;
use crate::{
    Content, FramePlan, FrameSet, Gpu, Layer, Picture, PlaneImporter, Planes, RenderError, Slot,
    Target,
};

/// How far beyond its box a text that is being uncovered may reach: to the left, up and down, as
/// shares of the box.
const UNCOVERED_LEFT: f64 = 0.05;
const UNCOVERED_ABOVE: f64 = 0.2;
/// Canvas pixels between two sides that are the same.
const SAME_SIZE: f64 = 1e-6;

/// One per thread that draws.
pub struct Compositor {
    shop: Workshop,
    painter: Painter,
    effects: Effects,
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
struct LayValues {
    cover: Cover,
    colour: [f32; 4],
    corner: [f32; 2],
    weight: f32,
    rest: f32,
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

/// The canvas as it is drawn, and how large.
struct Ground {
    sheet: Sheet,
    /// From canvas pixels to its own.
    scale: (f64, f64),
    canvas: (u32, u32),
    /// What the next draw finds in it.
    before: Before,
}

impl Ground {
    fn area(&self) -> Rect {
        let (width, height) = self.sheet.size;
        Rect::new(0.0, 0.0, width.into(), height.into())
    }

    fn place(&self) -> Affine {
        Affine::scale_non_uniform(self.scale.0, self.scale.1)
    }

    /// Whether this is the box of a clip that nobody gave one.
    fn is_filled_by(&self, clip_box: &ClipBox) -> bool {
        let area = clip_box.area;
        (area.x, area.y) == (0.0, 0.0)
            && (area.w, area.h) == (self.canvas.0.into(), self.canvas.1.into())
            && clip_box.fit == Fit::Contain
            && clip_box.scale == 1.0
            && clip_box.radius == 0.0
    }

    fn rect(&self, rect: clip_box::Rect) -> Rect {
        let rect = Rect::new(rect.x, rect.y, rect.x + rect.w, rect.y + rect.h);
        self.place().transform_rect_bbox(rect)
    }
}

impl Compositor {
    pub fn new(gpu: Arc<Gpu>, importer: Box<dyn PlaneImporter>) -> Result<Self, RenderError> {
        Ok(Self {
            painter: Painter::new(&gpu),
            shop: Workshop::new(gpu, importer),
            effects: Effects::default(),
            kept: HashMap::new(),
        })
    }

    pub fn gpu(&self) -> &Arc<Gpu> {
        &self.shop.gpu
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
        self.painter.clear();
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
        };
        for kept in self.kept.values_mut() {
            kept.is_used = false;
        }
        for layer in &plan.layers {
            let opacity = layer.opacity * layer.motion.fade;
            if opacity > 0.0 {
                self.lay(layer, frames, &mut ground, opacity)?;
            }
        }
        if ground.before != Before::Keep {
            let nothing = Cover::of(Rect::ZERO, 0.0);
            let area = whole(&ground.sheet);
            solid(&mut self.shop, &mut ground, nothing, [0.0; 4], area);
        }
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
    }

    fn lay(
        &mut self,
        layer: &Layer,
        frames: &FrameSet,
        ground: &mut Ground,
        opacity: f64,
    ) -> Result<(), RenderError> {
        let shown = Shown::of(layer, ground, opacity);
        let Some(area) = pixels_of(shown.seen, ground.area()) else {
            return Ok(());
        };
        match &layer.content {
            Content::Solid(colour) => {
                solid(&mut self.shop, ground, shown.cover(), *colour, area);
            }
            Content::Footage => {
                if let Some(frame) = frames.get(&layer.item, Slot::Picture) {
                    let footage = self.shop.import(frame)?;
                    self.lay_footage(&footage, layer, &shown, area, ground);
                }
            }
            Content::Nodes(lists) => self.lay_nodes(layer, lists, frames, &shown, ground)?,
        }
        Ok(())
    }

    fn lay_footage(
        &mut self,
        footage: &Footage,
        layer: &Layer,
        shown: &Shown,
        area: Area,
        ground: &mut Ground,
    ) {
        let place = footage::Place {
            to: &ground.sheet.view,
            area,
            corner: (0.0, 0.0),
            before: ground.before,
            content: shown.content,
            cover: shown.cover(),
        };
        let sigma = layer.cut.blur * ground.scale.1;
        let scene = shaded::Scene {
            footage,
            shaders: &layer.shaders,
            seconds: layer.seconds,
            content: shown.content,
            size: [
                shown.content.width() / ground.scale.0,
                shown.content.height() / ground.scale.1,
            ],
            seen: shown.seen,
        };
        let shaded = self.effects.draw(&mut self.shop, &scene);
        if sigma <= 0.0 {
            if let Some(shaded) = shaded {
                lay_region(&mut self.shop, ground, &shaded, shown.cover());
            } else {
                footage::draw(&mut self.shop, footage, &place);
                ground.before = Before::Keep;
            }
            return;
        }
        let reach = BLUR_REACH * sigma;
        let wanted = shown.seen.inflate(reach, reach);
        let most = ground.area().inflate(reach, reach);
        let Some(region) = region(&mut self.shop, wanted, most) else {
            return;
        };
        let solid = Shown {
            opacity: 1.0,
            ..*shown
        };
        if let Some(shaded) = shaded {
            let onto = (Before::EMPTY, Blend::Over);
            lay_into(&mut self.shop, &region, &shaded, solid.cover(), onto);
        } else {
            let place = footage::Place {
                to: &region.sheet.view,
                area: whole(&region.sheet),
                corner: region.corner,
                before: Before::EMPTY,
                cover: solid.cover(),
                ..place
            };
            footage::draw(&mut self.shop, footage, &place);
        }
        let soft = Region {
            sheet: self.shop.blurred(&region.sheet, sigma),
            ..region
        };
        let cover = Cover::of(ground.area(), shown.opacity);
        lay_region(&mut self.shop, ground, &soft, cover);
    }

    fn lay_nodes(
        &mut self,
        layer: &Layer,
        lists: &[Arc<DrawList>],
        frames: &FrameSet,
        shown: &Shown,
        ground: &mut Ground,
    ) -> Result<(), RenderError> {
        let Some(first) = lists.first() else {
            return Ok(());
        };
        let place = ground.place() * moved(layer, ground.canvas) * motion_of(layer, first);
        let blur = layer.motion.blur.unwrap_or(0.0) / 100.0 * f64::from(ground.canvas.1);
        let manner = Manner {
            base: place,
            sigma: blur * scale_of(place) + layer.cut.blur * ground.scale.1,
            most: ground.area(),
        };
        let mut cover = shown.cover();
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
            let painted = self
                .painter
                .paint(&mut self.shop, &list.commands, &lookup, manner)?;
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

/// Where a layer shows on the canvas texture, and how strongly.
#[derive(Clone, Copy, Debug)]
struct Shown {
    seen: Rect,
    /// The box whose corners are round.
    frame: Rect,
    content: Rect,
    radius: f64,
    opacity: f64,
}

impl Shown {
    fn of(layer: &Layer, ground: &Ground, opacity: f64) -> Self {
        let Some(clip_box) = &layer.clip_box else {
            let area = ground.area();
            return Self {
                seen: area,
                frame: area,
                content: area,
                radius: 0.0,
                opacity,
            };
        };
        if matches!(layer.content, Content::Footage) {
            if ground.is_filled_by(clip_box) {
                return Self::on_even_sides(ground.rect(clip_box.content), ground.area(), opacity);
            }
            let rest = layer.resting_area.unwrap_or(clip_box.area);
            return Self::on_whole_pixels(clip_box, rest, ground.scale, opacity);
        }
        let frame = ground.rect(clip_box.area);
        let content = ground.rect(clip_box.content);
        if reaches_beyond(&layer.content, clip_box) {
            let area = ground.area();
            return Self {
                seen: area,
                frame: area,
                content,
                radius: 0.0,
                opacity,
            };
        }
        Self {
            seen: frame,
            frame,
            content,
            radius: clip_box.radius * ground.scale.0,
            opacity,
        }
    }

    /// A picture without a box of its own is an even number of pixels wide and high, like the video
    /// it is exported to, and lies in the middle.
    fn on_even_sides(picture: Rect, canvas: Rect, opacity: f64) -> Self {
        let even = |side: f64, most: f64| (round(side / 2.0) * 2.0).clamp(1.0, most);
        let size = Size::new(
            even(picture.width(), canvas.width()),
            even(picture.height(), canvas.height()),
        );
        let corner = (
            ((canvas.width() - size.width) / 2.0).floor(),
            ((canvas.height() - size.height) / 2.0).floor(),
        );
        let content = Rect::from_origin_size(corner, size);
        Self {
            seen: content,
            frame: canvas,
            content,
            radius: 0.0,
            opacity,
        }
    }

    /// Footage begins and ends between pixels. Each edge is rounded on its own where the box rests,
    /// so boxes that share an edge meet, and a box that moves keeps its size.
    fn on_whole_pixels(
        clip_box: &ClipBox,
        rest: clip_box::Rect,
        (across, down): (f64, f64),
        opacity: f64,
    ) -> Self {
        let (area, content) = (clip_box.area, clip_box.content);
        let resting = Rect::new(rest.x, rest.y, rest.x + rest.w, rest.y + rest.h);
        let resting = rounded(Affine::scale_non_uniform(across, down).transform_rect_bbox(resting));
        let picture = Rect::from_origin_size(
            (content.x - area.x + rest.x, content.y - area.y + rest.y),
            (content.w, content.h),
        );
        let picture = rounded(Affine::scale_non_uniform(across, down).transform_rect_bbox(picture));
        let moved = Vec2::new(
            round(area.x * across) - resting.x0,
            round(area.y * down) - resting.y0,
        );
        let (frame, content) = (resting + moved, picture + moved);
        let radius = round(clip_box.radius * across.min(down));
        Self {
            seen: frame.intersect(content),
            frame,
            content,
            radius: radius.min((frame.width().min(frame.height()) / 2.0).floor()),
            opacity,
        }
    }

    fn cover(&self) -> Cover {
        Cover::of(self.seen, self.opacity).with_corners(self.frame, self.radius)
    }
}

/// A drawing that was laid out in the box itself may draw past it, as the shadow of a component does.
/// One that was placed in it like a picture is cut off at the box.
fn reaches_beyond(content: &Content, clip_box: &ClipBox) -> bool {
    let Content::Nodes(lists) = content else {
        return false;
    };
    let area = clip_box.area;
    let is_laid_out_in_it = lists.first().is_some_and(|list| {
        let [width, height] = list.frame.size;
        (width - area.w).abs() < SAME_SIZE && (height - area.h).abs() < SAME_SIZE
    });
    is_laid_out_in_it && clip_box.radius == 0.0
}

/// To whole pixels, halves upwards, and at least one pixel wide and high.
fn rounded(rect: Rect) -> Rect {
    let (left, top) = (round(rect.x0), round(rect.y0));
    let right = round(rect.x1).max(left + 1.0);
    let bottom = round(rect.y1).max(top + 1.0);
    Rect::new(left, top, right, bottom)
}

fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// How a transition moves and zooms what has no box of its own. A box was moved before.
fn moved(layer: &Layer, canvas: (u32, u32)) -> Affine {
    if layer.clip_box.is_some() {
        return Affine::IDENTITY;
    }
    let middle = Vec2::new(f64::from(canvas.0), f64::from(canvas.1)) / 2.0;
    let shift = Vec2::new(layer.cut.shift_x, layer.cut.shift_y);
    Affine::translate(middle + shift) * Affine::scale(layer.cut.zoom) * Affine::translate(-middle)
}

/// The moves of an item turn and scale it about the middle of its box.
fn motion_of(layer: &Layer, list: &DrawList) -> Affine {
    let motion = &layer.motion;
    let [width, height] = list.frame.size;
    let middle = list.frame.place * uncut_scene::kurbo::Point::new(width / 2.0, height / 2.0);
    let middle = middle.to_vec2();
    Affine::translate(middle + Vec2::new(motion.dx, motion.dy))
        * turn(motion.rotate.unwrap_or(0.0))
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

fn whole(sheet: &Sheet) -> Area {
    [0, 0, sheet.size.0, sheet.size.1]
}

/// The pixels that a rectangle touches.
fn pixels_of(rect: Rect, most: Rect) -> Option<Area> {
    let seen = rect.intersect(most);
    if seen.width() <= 0.0 || seen.height() <= 0.0 {
        return None;
    }
    let (x, y) = (seen.x0.floor() as u32, seen.y0.floor() as u32);
    let (right, bottom) = (seen.x1.ceil() as u32, seen.y1.ceil() as u32);
    Some([x, y, right - x, bottom - y])
}

fn solid(shop: &mut Workshop, ground: &mut Ground, cover: Cover, colour: [f32; 4], area: Area) {
    let values = LayValues {
        cover,
        colour,
        ..LayValues::zeroed()
    };
    shop.draw(&Draw {
        program: Program::Solid,
        values: &values,
        pictures: &[],
        volume: None,
        to: &ground.sheet.view,
        format: WORKING,
        area,
        before: ground.before,
        blend: Blend::Over,
    });
    ground.before = Before::Keep;
}

fn lay_region(shop: &mut Workshop, ground: &mut Ground, region: &Region, cover: Cover) {
    let to = Region {
        sheet: ground.sheet.clone(),
        corner: (0.0, 0.0),
    };
    if lay_into(shop, &to, region, cover, (ground.before, Blend::Over)) {
        ground.before = Before::Keep;
    }
}

/// Whether the two touch.
pub(crate) fn lay_into(
    shop: &mut Workshop,
    to: &Region,
    region: &Region,
    cover: Cover,
    (before, blend): (Before, Blend),
) -> bool {
    let corner = Vec2::new(to.corner.0, to.corner.1);
    let Some(area) = pixels_of(region.area() - corner, to.area() - corner) else {
        return false;
    };
    let values = LayValues {
        cover: cover.starting_at(to.corner),
        corner: [region.corner.0 as f32, region.corner.1 as f32],
        weight: 1.0,
        ..LayValues::zeroed()
    };
    shop.draw(&Draw {
        program: Program::Lay,
        values: &values,
        pictures: &[&region.sheet.view],
        volume: None,
        to: &to.sheet.view,
        format: WORKING,
        area,
        before,
        blend,
    });
    true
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

//! Turns draw lists into pixels. Shapes and letters go through vello. Whatever it can't do as wanted
//! (gradients without bands, blurs, scaled pictures) is drawn on its own before and handed over as a
//! texture.

mod gradient;
mod layers;
mod outlines;
mod pictures;
mod pieces;
mod region;
mod shader;
mod space;

use std::sync::Arc;

use glifo::{FontEmbolden, Glyph};
use uncut_media::Frame;
use uncut_scene::kurbo::{self, Affine, BezPath, Diagonal2, Join, Rect, Stroke, StrokeOpts};
use uncut_scene::peniko::color::{AlphaColor, Srgb};
use uncut_scene::peniko::{Extend, ImageQuality, ImageSampler};
use uncut_scene::{
    BLUR_REACH, CURVE_TOLERANCE, Cap, Color, Command, Fill, Fit, Geometry, Letters, Paint,
    PictureSource, Run, STEM_ROOM, StrokeLine, bounds_of, scale_of, stem_growth,
};
use vello_gpu::{
    Image, ImageSource, RenderOptions, RenderTarget, RenderTargetConfig, Renderer, ResetOptions,
    Resources, Scene, TargetInit, TextureBindings, TextureId, TextureRegion,
};
use wgpu::{Device, TextureView};

use crate::space::Stage;
use crate::textures::WORKING;
use crate::workshop::Workshop;
use crate::{Gpu, RenderError};

pub(crate) use layers::seen_through;
pub(crate) use region::{Region, region};

pub(crate) use pictures::rasterised;

use outlines::{Outlines, Pen, has_colours};
use pictures::{Patch, Rasters, Sitting, fitted};
use pieces::PiecePress;
use space::Boxed;

/// A blur of fewer pixels than this isn't seen.
const LEAST_SIGMA: f64 = 0.1;
/// By how many pixels a line may leave the curve it stands for.
const SMOOTH: f64 = 0.04;
/// Vello's blurred box leaves out the root of two in its error function.
const VELLO_SIGMA: f64 = std::f64::consts::SQRT_2;

/// Gives the decoded picture behind an entry of a list.
pub(crate) type Lookup<'a> = dyn Fn(usize) -> Option<&'a Arc<Frame>> + 'a;

pub(crate) struct Painter {
    renderer: Renderer,
    resources: Resources,
    spare: Vec<Scene>,
    rasters: Rasters,
    outlines: Outlines,
    pieces: PiecePress,
    stage: Option<Stage>,
    textures: u64,
    /// `Manner::grown` of what is being painted.
    grown: f64,
}

/// How a list is painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Manner {
    /// From the list's pixels to those of the canvas texture.
    pub base: Affine,
    /// Of a blur over all of it, in pixels of the canvas texture.
    pub sigma: f64,
    /// The part of the canvas texture that is seen.
    pub most: Rect,
    /// How many times as large a move makes it, which `base` holds too.
    pub grown: f64,
}

/// A region that is being painted.
struct Canvas {
    region: Region,
    scene: Scene,
    /// Whether a part of it is painted already, and the scene goes over that.
    is_begun: bool,
    /// Those that cut whatever comes next.
    clips: Vec<(Geometry, Affine)>,
    bindings: TextureBindings,
    /// From the list's pixels to the region's.
    base: Affine,
    /// From the canvas texture's pixels to the region's.
    from_canvas: Affine,
    area: Rect,
}

impl Painter {
    pub fn new(gpu: &Gpu) -> Self {
        let config = RenderTargetConfig {
            format: WORKING,
            width: 1920,
            height: 1080,
        };
        let (renderer, resources) = Renderer::new(&gpu.device, &gpu.queue, &config);
        Self {
            renderer,
            resources,
            spare: Vec::new(),
            rasters: Rasters::default(),
            outlines: Outlines::default(),
            pieces: PiecePress::new(&gpu.device),
            stage: None,
            textures: 0,
            grown: 1.0,
        }
    }

    pub fn clear(&mut self, device: &Device) {
        self.rasters.clear();
        self.outlines.clear();
        self.spare.clear();
        if let Some(stage) = &mut self.stage {
            stage.clear(device);
        }
        self.renderer.reset_and_shrink(&mut self.resources);
    }

    #[cfg(test)]
    pub fn has_ready_solids(&self) -> bool {
        self.stage.is_some()
    }

    /// None when nothing of it is seen.
    pub fn paint(
        &mut self,
        shop: &mut Workshop,
        commands: &[Command],
        lookup: &Lookup,
        manner: &Manner,
    ) -> Result<Option<Region>, RenderError> {
        let Some(bounds) = bounds_of(commands) else {
            return Ok(None);
        };
        let Manner {
            base,
            sigma,
            most,
            grown,
        } = *manner;
        self.grown = grown;
        let reach = BLUR_REACH * sigma;
        let bounds = base
            .transform_rect_bbox(bounds.inflate(STEM_ROOM, STEM_ROOM))
            .inflate(reach, reach);
        let Some(region) = region(shop, bounds, most.inflate(reach, reach)) else {
            return Ok(None);
        };
        self.paint_region(shop, commands, lookup, base, &region)?;
        if sigma <= 0.0 {
            return Ok(Some(region));
        }
        Ok(Some(Region {
            sheet: shop.blurred(&region.sheet, sigma),
            ..region
        }))
    }

    fn paint_region(
        &mut self,
        shop: &mut Workshop,
        commands: &[Command],
        lookup: &Lookup,
        base: Affine,
        region: &Region,
    ) -> Result<(), RenderError> {
        let from_canvas = region.to_canvas().inverse();
        let mut canvas = Canvas {
            region: region.clone(),
            scene: self.scene(region.sheet.size)?,
            is_begun: false,
            clips: Vec::new(),
            bindings: TextureBindings::new(),
            base: from_canvas * base,
            from_canvas,
            area: region.area(),
        };
        for command in commands {
            self.add(shop, command, lookup, base, &mut canvas)?;
        }
        self.flush(shop, &mut canvas)?;
        self.spare.push(canvas.scene);
        Ok(())
    }

    /// Paints what the scene holds, so that what follows can read it.
    fn flush(&mut self, shop: &mut Workshop, canvas: &mut Canvas) -> Result<(), RenderError> {
        for _ in &canvas.clips {
            canvas.scene.pop_clip();
        }
        let target = RenderTarget {
            view: &canvas.region.sheet.view,
            depth_view: None,
        };
        let mut options = RenderOptions::default();
        if canvas.is_begun {
            options.target_init = TargetInit::SrcOver;
        }
        self.renderer
            .render(
                &canvas.scene,
                &mut self.resources,
                &mut shop.encoder,
                target,
                &canvas.bindings,
                options,
            )
            .map_err(|error| RenderError::Unsupported(error.to_string()))?;
        canvas.is_begun = true;
        canvas.scene.reset();
        canvas.bindings = TextureBindings::new();
        for (geometry, place) in &canvas.clips {
            cut(&mut canvas.scene, geometry, canvas.base * *place);
        }
        Ok(())
    }

    fn scene(&mut self, (width, height): (u32, u32)) -> Result<Scene, RenderError> {
        let too_large = || RenderError::Unsupported(format!("a drawing of {width}×{height}"));
        let size = (
            u16::try_from(width).map_err(|_| too_large())?,
            u16::try_from(height).map_err(|_| too_large())?,
        );
        let mut scene = self
            .spare
            .pop()
            .unwrap_or_else(|| Scene::new(size.0, size.1));
        scene.reset_with(ResetOptions {
            size: Some(size),
            ..Default::default()
        });
        Ok(scene)
    }

    fn add(
        &mut self,
        shop: &mut Workshop,
        command: &Command,
        lookup: &Lookup,
        base: Affine,
        canvas: &mut Canvas,
    ) -> Result<(), RenderError> {
        match command {
            Command::Fill {
                geometry,
                place,
                paint,
            } => {
                if self.set_paint(shop, command, (paint, *place), base, canvas) {
                    fill(&mut canvas.scene, geometry, canvas.base * *place);
                }
            }
            Command::Stroke {
                geometry,
                place,
                paint,
                line,
            } => {
                if self.set_paint(shop, command, (paint, *place), base, canvas) {
                    canvas.scene.set_transform(canvas.base * *place);
                    let scale = scale_of(canvas.base * *place);
                    let outline = outlined(geometry, line, scale);
                    canvas.scene.fill_path(&smooth(&outline, scale));
                }
            }
            Command::Soft {
                rect,
                radius,
                sigma,
                color,
                place,
            } => {
                canvas.scene.set_paint(solid(*color));
                canvas.scene.reset_paint_transform();
                let place = canvas.base * *place;
                canvas.scene.set_transform(place);
                if *sigma > LEAST_SIGMA {
                    let (radius, sigma) = (*radius as f32, (*sigma * VELLO_SIGMA) as f32);
                    canvas.scene.fill_blurred_rounded_rect(rect, radius, sigma);
                } else {
                    let sharp = Geometry::Rounded(*rect, [*radius; 4]);
                    fill(&mut canvas.scene, &sharp, place);
                }
            }
            Command::Letters {
                letters,
                place,
                paint,
                stroke,
            } => {
                if self.set_paint(shop, command, (paint, *place), base, canvas) {
                    let on_canvas = canvas.base * *place;
                    canvas.scene.set_transform(on_canvas);
                    let size = f64::from(letters.laid.runs[letters.run].size);
                    let growth = match stroke {
                        Some(_) => 0.0,
                        None => stem_growth(&paint.fill, size, scale_of(*place) * self.grown),
                    };
                    // A move takes the pixels that letters stand on along with it, a preview doesn't.
                    let seen = if self.grown == 1.0 {
                        *place
                    } else {
                        base * *place
                    };
                    let seen = (seen, scale_of(on_canvas));
                    self.write(&mut canvas.scene, letters, seen, growth, *stroke)?;
                }
            }
            Command::Picture {
                source,
                rect,
                radius,
                place,
                opacity,
            } => {
                let (picture, fit, focus) = match source {
                    PictureSource::Decoded { index, fit, focus } => match lookup(*index) {
                        Some(frame) => (shop.import(frame)?, *fit, *focus),
                        None => return Ok(()),
                    },
                    PictureSource::Bitmap(bitmap) => {
                        (self.rasters.bitmap(shop, bitmap), Fit::Fill, [0.5; 2])
                    }
                };
                let sitting = Sitting {
                    rect: *rect,
                    fit,
                    focus,
                };
                let Some(patch) = fitted(shop, &picture, &sitting, base * *place) else {
                    return Ok(());
                };
                self.lay_patch(canvas, &patch, *place, *radius, *opacity);
            }
            Command::Drawing {
                drawing,
                place,
                opacity,
            } => {
                if let Some(patch) = self.rasters.drawing(shop, drawing, base * *place) {
                    self.lay_patch(canvas, &patch, *place, 0.0, *opacity);
                }
            }
            Command::Shader {
                shader,
                size,
                place,
                opacity,
            } => {
                let place = base * *place;
                if let Some(region) = shader::draw(shop, shader, *size, place, canvas.area)? {
                    self.lay_within(canvas, &region, *size, place, *opacity);
                }
            }
            Command::Pieces {
                pieces,
                place,
                opacity,
            } => {
                let bounds = command
                    .bounds()
                    .map(|bounds| base.transform_rect_bbox(bounds));
                let Some(region) = bounds.and_then(|bounds| region(shop, bounds, canvas.area))
                else {
                    return Ok(());
                };
                let finer = halvings_to(scale_of(base));
                let (width, height) = region.sheet.size;
                let fine = shop.lend((width << finer, height << finer));
                let place = Affine::scale(f64::from(1_u32 << finer))
                    * region.to_canvas().inverse()
                    * base
                    * *place;
                self.pieces.draw(shop, pieces, place, *opacity, &fine);
                let region = Region {
                    sheet: shop.halved(&fine, finer),
                    ..region
                };
                self.lay_region(canvas, &region, 1.0);
            }
            Command::Space {
                space,
                size,
                place,
                opacity,
            } => {
                let own = Boxed {
                    space,
                    size: *size,
                    place: *place,
                    opacity: *opacity,
                };
                self.add_space(shop, &own, lookup, base, canvas)?;
            }
            Command::Clip { geometry, place } => {
                cut(&mut canvas.scene, geometry, canvas.base * *place);
                canvas.clips.push((geometry.clone(), *place));
            }
            Command::Unclip => {
                canvas.scene.pop_clip();
                canvas.clips.pop();
            }
            Command::Layer(layer) => self.add_layer(shop, layer, lookup, base, canvas)?,
        }
        Ok(())
    }

    /// The texture of a region over the place it stands for.
    fn lay_region(&mut self, canvas: &mut Canvas, region: &Region, opacity: f64) {
        let image = self.image(canvas, &region.sheet.view, ImageQuality::Low, opacity);
        canvas.scene.set_paint(image);
        let place = canvas.from_canvas * region.to_canvas();
        canvas.scene.set_paint_transform(place);
        canvas.scene.set_transform(Affine::IDENTITY);
        let area = canvas.from_canvas.transform_rect_bbox(region.area());
        canvas.scene.fill_rect(&area);
    }

    /// The same, but only inside a box, whose edges are smooth. `place` leads from the box to the
    /// canvas texture.
    fn lay_within(
        &mut self,
        canvas: &mut Canvas,
        region: &Region,
        [width, height]: [f64; 2],
        place: Affine,
        opacity: f64,
    ) {
        let image = self.image(canvas, &region.sheet.view, ImageQuality::Low, opacity);
        canvas.scene.set_paint(image);
        let to_box = place.inverse() * region.to_canvas();
        canvas.scene.set_paint_transform(to_box);
        canvas.scene.set_transform(canvas.from_canvas * place);
        canvas.scene.fill_rect(&Rect::new(0.0, 0.0, width, height));
    }

    /// False when there is nothing to paint with.
    fn set_paint(
        &mut self,
        shop: &mut Workshop,
        command: &Command,
        (paint, place): (&Paint, Affine),
        base: Affine,
        canvas: &mut Canvas,
    ) -> bool {
        if let Fill::Solid(color) = &paint.fill {
            canvas.scene.set_paint(solid(*color));
            canvas.scene.reset_paint_transform();
            return true;
        }
        let place = base * place;
        let Some(bounds) = command.bounds().filter(|_| place.determinant() != 0.0) else {
            return false;
        };
        let bounds = base.transform_rect_bbox(bounds);
        let Some(region) = gradient::draw(shop, paint, place, bounds, canvas.area) else {
            return false;
        };
        let image = self.image(canvas, &region.sheet.view, ImageQuality::Low, 1.0);
        canvas.scene.set_paint(image);
        canvas
            .scene
            .set_paint_transform(place.inverse() * region.to_canvas());
        true
    }

    fn lay_patch(
        &mut self,
        canvas: &mut Canvas,
        patch: &Patch,
        place: Affine,
        radius: f64,
        opacity: f64,
    ) {
        let image = self.image(canvas, &patch.view, ImageQuality::Medium, opacity);
        canvas.scene.set_paint(image);
        canvas.scene.set_paint_transform(patch.place);
        canvas.scene.set_transform(canvas.base * place);
        if radius > 0.0 {
            fill(
                &mut canvas.scene,
                &Geometry::Rounded(patch.covers, [radius; 4]),
                canvas.base * place,
            );
        } else {
            canvas.scene.fill_rect(&patch.covers);
        }
    }

    fn image(
        &mut self,
        canvas: &mut Canvas,
        view: &TextureView,
        quality: ImageQuality,
        opacity: f64,
    ) -> Image {
        self.textures += 1;
        let id = TextureId(self.textures);
        canvas.bindings.insert(id, view.clone());
        Image {
            image: ImageSource::external_texture(id, TextureRegion::Full, true),
            sampler: ImageSampler {
                x_extend: Extend::Pad,
                y_extend: Extend::Pad,
                quality,
                alpha: opacity as f32,
            },
        }
    }

    fn write(
        &mut self,
        scene: &mut Scene,
        letters: &Letters,
        (place, scale): (Affine, f64),
        growth: f64,
        stroke: Option<f64>,
    ) -> Result<(), RenderError> {
        let run = &letters.laid.runs[letters.run];
        // What a letter grows by goes up, so that it still stands sharply on its line.
        let lift = if stroke.is_some() {
            0.0
        } else {
            growth * run.lift
        };
        let glyphs = run.glyphs[letters.glyphs.clone()]
            .iter()
            .map(|glyph| Glyph {
                id: glyph.id,
                x: if letters.is_on_quarters {
                    on_a_quarter(glyph.x, place)
                } else {
                    glyph.x
                },
                y: glyph.y - lift as f32,
            });
        if !has_colours(run) {
            let pen = Pen {
                grown: embolden(run, growth),
                stroke,
                scale,
            };
            let upright = Affine::new([1.0, 0.0, run.skew, -1.0, 0.0, 0.0]);
            for glyph in glyphs {
                if let Some(outline) = self.outlines.of(run, glyph.id, &pen) {
                    let place = Affine::translate((f64::from(glyph.x), f64::from(glyph.y)));
                    scene.fill_path(&(place * upright * &*outline));
                }
            }
            return Ok(());
        }
        if let Some(width) = stroke {
            scene.set_stroke(
                Stroke::new(width)
                    .with_join(Join::Miter)
                    .with_miter_limit(4.0),
            );
        }
        // The atlas would round places to quarters of a pixel, and clears letters that a picture not
        // yet submitted still needs.
        let builder = scene
            .glyph_run(&mut self.resources, &run.font)
            .atlas_cache(false)
            .font_size(run.size)
            .hint(false)
            .normalized_coords(&run.coords)
            .font_embolden(
                FontEmbolden::new(embolden(run, growth)).with_tolerance(CURVE_TOLERANCE),
            );
        let builder = if run.skew == 0.0 {
            builder
        } else {
            builder.glyph_transform(Affine::skew(-run.skew, 0.0))
        };
        let written = match stroke {
            Some(_) => builder.stroke_glyphs(glyphs),
            None => builder.fill_glyphs(glyphs),
        };
        written.map_err(|error| RenderError::Unsupported(error.to_string()))
    }
}

/// How often a picture about as fine as the canvas is halved until it is as small as it is shown.
/// Pieces that touch cover each other's edges, more so the smaller they are drawn.
fn halvings_to(scale: f64) -> u32 {
    const MOST: f64 = 2.0;
    (-libm::log2(scale.max(1e-3))).round().clamp(0.0, MOST) as u32
}

/// The nearest place across the canvas at a quarter of a pixel.
fn on_a_quarter(x: f32, place: Affine) -> f32 {
    let [across, _, _, _, left, _] = place.as_coeffs();
    let wanted = ((f64::from(x) * across + left) * 4.0 + 0.5).floor() / 4.0;
    ((wanted - left) / across) as f32
}

/// Letters grow a little on each side, and more where a font has no bold of its own.
fn embolden(run: &Run, growth: f64) -> Diagonal2 {
    let size = f64::from(run.size);
    let bold = if run.is_emboldened {
        // As Skia does it: a 24th of the size up to 9 pixels, a 32nd from 36 on.
        let along = ((size - 9.0) / 27.0).clamp(0.0, 1.0);
        size * uncut_maths::mix(1.0 / 24.0, 1.0 / 32.0, along) / 2.0
    } else {
        0.0
    };
    Diagonal2::new(growth + bold, growth * run.lift + bold)
}

fn pen(line: &StrokeLine, geometry: &Geometry) -> Stroke {
    let cap = match line.cap {
        Cap::Butt => kurbo::Cap::Butt,
        Cap::Round => kurbo::Cap::Round,
        Cap::Square => kurbo::Cap::Square,
    };
    let is_round = line.cap == Cap::Round && !matches!(geometry, Geometry::Rect(_));
    let join = if is_round { Join::Round } else { Join::Miter };
    let pen = Stroke::new(line.width).with_caps(cap).with_join(join);
    if line.dash.is_empty() {
        pen
    } else {
        pen.with_dashes(0.0, line.dash.iter().copied())
    }
}

fn outlined(geometry: &Geometry, line: &StrokeLine, scale: f64) -> BezPath {
    let tolerance = SMOOTH / scale.max(1e-3);
    let options = StrokeOpts::default();
    kurbo::stroke(
        geometry.to_path(),
        &pen(line, geometry),
        &options,
        tolerance,
    )
}

/// The path in lines, finer than vello cuts its curves, whose small circles have corners.
fn smooth(path: &BezPath, scale: f64) -> BezPath {
    let mut lines = BezPath::new();
    kurbo::flatten(path, SMOOTH / scale.max(1e-3), |line| lines.push(line));
    lines
}

fn cut(scene: &mut Scene, geometry: &Geometry, place: Affine) {
    scene.set_transform(place);
    match geometry {
        Geometry::Rect(rect) => scene.push_clip_rect(rect),
        other => scene.push_clip_path(&smooth(&other.to_path(), scale_of(place))),
    }
}

fn fill(scene: &mut Scene, geometry: &Geometry, place: Affine) {
    scene.set_transform(place);
    let scale = scale_of(place);
    match geometry {
        Geometry::Rect(rect) => scene.fill_rect(rect),
        Geometry::Path(path) => scene.fill_path(&smooth(path, scale)),
        Geometry::Rounded(rect, _) if rect.is_zero_area() => {}
        rounded @ Geometry::Rounded(..) => scene.fill_path(&smooth(&rounded.to_path(), scale)),
    }
}

fn solid(Color(channels): Color) -> AlphaColor<Srgb> {
    AlphaColor::new(channels)
}

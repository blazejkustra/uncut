//! Turns draw lists into pixels. Shapes and letters go through vello. Whatever it can't do as wanted
//! (gradients without bands, blurs, scaled pictures) is drawn on its own before and handed over as a
//! texture.

mod gradient;
mod pictures;
mod region;

use std::sync::Arc;

use glifo::{FontEmbolden, Glyph};
use uncut_media::Frame;
use uncut_scene::kurbo::{Affine, Diagonal2, Join, Rect, Stroke};
use uncut_scene::peniko::color::{AlphaColor, Srgb};
use uncut_scene::peniko::{Extend, ImageQuality, ImageSampler};
use uncut_scene::{
    CURVE_TOLERANCE, Color, Command, Fill, Fit, Geometry, Layer, Letters, Paint, PictureSource,
    Run, STEM_ROOM, bounds_of, scale_of, stem_growth,
};
use vello_gpu::{
    Image, ImageSource, RenderOptions, RenderTarget, RenderTargetConfig, Renderer, ResetOptions,
    Resources, Scene, TextureBindings, TextureId, TextureRegion,
};
use wgpu::TextureView;

use crate::textures::WORKING;
use crate::workshop::Workshop;
use crate::{Gpu, RenderError};

pub(crate) use region::{Region, region};

pub(crate) use pictures::rasterised;

use pictures::{Patch, Rasters, fitted};

/// Beyond this many sigmas nothing is left of a blur.
pub(crate) const BLUR_REACH: f64 = 3.0;

/// Gives the decoded picture behind an entry of a list.
pub(crate) type Lookup<'a> = dyn Fn(usize) -> Option<&'a Arc<Frame>> + 'a;

pub(crate) struct Painter {
    renderer: Renderer,
    resources: Resources,
    spare: Vec<Scene>,
    rasters: Rasters,
    textures: u64,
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
}

/// A region that is being painted.
struct Canvas {
    scene: Scene,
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
            textures: 0,
        }
    }

    pub fn clear(&mut self) {
        self.rasters.clear();
        self.spare.clear();
        self.renderer.reset_and_shrink(&mut self.resources);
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
        let Manner { base, sigma, most } = *manner;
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
            scene: self.scene(region.sheet.size)?,
            bindings: TextureBindings::new(),
            base: from_canvas * base,
            from_canvas,
            area: region.area(),
        };
        for command in commands {
            self.add(shop, command, lookup, base, &mut canvas)?;
        }
        let target = RenderTarget {
            view: &region.sheet.view,
            depth_view: None,
        };
        self.renderer
            .render(
                &canvas.scene,
                &mut self.resources,
                &mut shop.encoder,
                target,
                &canvas.bindings,
                RenderOptions::default(),
            )
            .map_err(|error| RenderError::Unsupported(error.to_string()))?;
        self.spare.push(canvas.scene);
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
                    canvas.scene.set_transform(canvas.base * *place);
                    fill(&mut canvas.scene, geometry);
                }
            }
            Command::Stroke {
                geometry,
                place,
                paint,
                width,
            } => {
                if self.set_paint(shop, command, (paint, *place), base, canvas) {
                    canvas.scene.set_transform(canvas.base * *place);
                    let line = Stroke::new(*width).with_join(Join::Miter);
                    canvas.scene.set_stroke(line);
                    canvas.scene.stroke_path(&geometry.to_path());
                }
            }
            Command::Letters {
                letters,
                place,
                paint,
                stroke,
            } => {
                if self.set_paint(shop, command, (paint, *place), base, canvas) {
                    canvas.scene.set_transform(canvas.base * *place);
                    let growth = match stroke {
                        Some(_) => 0.0,
                        None => stem_growth(&paint.fill),
                    };
                    self.write(&mut canvas.scene, letters, growth, *stroke)?;
                }
            }
            Command::Picture {
                source,
                rect,
                radius,
                place,
                opacity,
            } => {
                let (picture, fit) = match source {
                    PictureSource::Decoded { index, fit } => match lookup(*index) {
                        Some(frame) => (shop.import(frame)?, *fit),
                        None => return Ok(()),
                    },
                    PictureSource::Bitmap(bitmap) => (self.rasters.bitmap(shop, bitmap), Fit::Fill),
                };
                let Some(patch) = fitted(shop, &picture, *rect, fit, base * *place) else {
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
            Command::Clip { geometry, place } => {
                canvas.scene.set_transform(canvas.base * *place);
                match geometry {
                    Geometry::Rect(rect) => canvas.scene.push_clip_rect(rect),
                    other => canvas.scene.push_clip_path(&other.to_path()),
                }
            }
            Command::Unclip => canvas.scene.pop_clip(),
            Command::Layer(layer) => self.add_layer(shop, layer, lookup, base, canvas)?,
        }
        Ok(())
    }

    fn add_layer(
        &mut self,
        shop: &mut Workshop,
        layer: &Layer,
        lookup: &Lookup,
        base: Affine,
        canvas: &mut Canvas,
    ) -> Result<(), RenderError> {
        let manner = Manner {
            base,
            sigma: layer.blur * scale_of(base),
            most: canvas.area,
        };
        let painted = self.paint(shop, &layer.commands, lookup, &manner)?;
        if let Some(region) = painted {
            let image = self.image(canvas, &region.sheet.view, ImageQuality::Low, layer.opacity);
            canvas.scene.set_paint(image);
            canvas
                .scene
                .set_paint_transform(canvas.from_canvas * region.to_canvas());
            canvas.scene.set_transform(Affine::IDENTITY);
            let area = canvas.from_canvas.transform_rect_bbox(region.area());
            canvas.scene.fill_rect(&area);
        }
        Ok(())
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
        growth: f64,
        stroke: Option<f64>,
    ) -> Result<(), RenderError> {
        let run = &letters.laid.runs[letters.run];
        // What a letter grows by goes up, so that it still stands sharply on its line.
        let lift = if stroke.is_some() { 0.0 } else { growth };
        let glyphs = run.glyphs[letters.glyphs.clone()]
            .iter()
            .map(|glyph| Glyph {
                id: glyph.id,
                x: glyph.x,
                y: glyph.y - lift as f32,
            });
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
            .font_embolden(embolden(run, growth));
        let builder = if run.skew == 0.0 {
            builder
        } else {
            builder.glyph_transform(Affine::skew(run.skew, 0.0))
        };
        let written = match stroke {
            Some(_) => builder.stroke_glyphs(glyphs),
            None => builder.fill_glyphs(glyphs),
        };
        written.map_err(|error| RenderError::Unsupported(error.to_string()))
    }
}

/// Letters grow a little on each side, and more where a font has no bold of its own.
fn embolden(run: &Run, growth: f64) -> FontEmbolden {
    let size = f64::from(run.size);
    let bold = if run.is_emboldened {
        // As Skia does it: a 24th of the size up to 9 pixels, a 32nd from 36 on.
        let along = ((size - 9.0) / 27.0).clamp(0.0, 1.0);
        size * uncut_maths::mix(1.0 / 24.0, 1.0 / 32.0, along) / 2.0
    } else {
        0.0
    };
    let growth = growth + bold;
    FontEmbolden::new(Diagonal2::new(growth, growth)).with_tolerance(CURVE_TOLERANCE)
}

fn fill(scene: &mut Scene, geometry: &Geometry) {
    match geometry {
        Geometry::Rect(rect) => scene.fill_rect(rect),
        Geometry::Path(path) => scene.fill_path(path),
        Geometry::Rounded(rect, _) if rect.is_zero_area() => {}
        rounded @ Geometry::Rounded(..) => scene.fill_path(&rounded.to_path()),
    }
}

fn solid(Color(channels): Color) -> AlphaColor<Srgb> {
    AlphaColor::new(channels)
}

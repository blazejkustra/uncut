//! The picture of a clip whose effects look around: drawn at its own size first, and kept for as long
//! as it stays the same.

use bytemuck::{Pod, Zeroable};
use uncut_scene::BLUR_REACH;
use uncut_scene::kurbo::Rect;
use wgpu::TextureView;

use super::finish::{Finish, Output};
use super::recipe::{GlowStep, Recipe};
use crate::cover::Cover;
use crate::footage::{self, Footage, Look};
use crate::ground::whole;
use crate::painter::Region;
use crate::passes::{Area, Before, Blend, Draw, Program};
use crate::textures::{Sheet, WORKING, stepped};
use crate::workshop::Workshop;

/// The sigma that the light of a glow keeps at least, in pixels as large as those it is halved to.
/// Beyond an edge its last pixel goes on, so with larger ones the edge would shine too much.
const FINEST_LIGHT: f64 = 3.0;

/// The same as `Values` in `plate.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Values {
    cover: Cover,
    finish: Finish,
    size: [f32; 2],
    corner: [f32; 2],
    shift: [f32; 2],
    glow_corner: [f32; 2],
    block: f32,
    split: f32,
    sharpen: f32,
    glow: f32,
    threshold: f32,
    is_joined: u32,
    sides: [f32; 2],
}

/// A step towards blocks.
struct Gathering {
    /// How many pixels become one, across and down.
    sides: (f64, f64),
    /// Which of the new pixels is the first one.
    corner: (f64, f64),
    size: (u32, u32),
    finish: Finish,
}

/// A part of a picture and what is still to be done to it when it is laid down.
#[derive(Clone)]
pub(super) struct Plate {
    /// The whole picture's size.
    pub size: (f64, f64),
    /// Its corner is counted in blocks when there are any.
    picture: Region,
    block: f64,
    split: f64,
    sharpen: f64,
    glow: Option<(Region, f64)>,
    /// Whether the colours are premultiplied, as those of a blurred picture are.
    is_joined: bool,
}

/// Where a plate goes.
pub(super) struct Onto<'a> {
    pub to: &'a TextureView,
    pub area: Area,
    pub before: Before,
    pub blend: Blend,
    pub cover: Cover,
    pub finish: Finish,
    /// The place in the picture of the target's first pixel.
    pub shift: (f64, f64),
    pub beside: Option<&'a TextureView>,
}

impl Plate {
    /// Draws what is needed to see `wanted` of the picture.
    pub fn new(
        shop: &mut Workshop,
        footage: &Footage,
        recipe: &Recipe,
        grades: Option<&TextureView>,
        (size, wanted): ((f64, f64), Rect),
    ) -> Self {
        let whole_picture = Rect::new(0.0, 0.0, size.0, size.1);
        let reach = BLUR_REACH * recipe.blur;
        let seen = wanted.inflate(reach, reach);
        let around = seen.inflate(recipe.reach(), recipe.reach());
        let mut plate = Self::plain(shop, footage, recipe, grades, (size, around));
        if recipe.block > 1.0 {
            plate = plate.in_blocks(shop, recipe, grades);
        }
        plate.split = recipe.split;
        plate.sharpen = recipe.sharpen;
        if let Some(glow) = &recipe.glow {
            if plate.split > 0.0 || plate.sharpen > 0.0 {
                let part = part_of(shop, around, whole_picture, 1.0);
                plate = plate.redrawn(shop, part, Output::Apart);
            }
            let around = part_of(shop, around, whole_picture, 1.0).area();
            plate.glow = Some((plate.glowing(shop, glow, around), glow.amount));
        }
        if recipe.blur > 0.0 {
            let part = part_of(shop, seen, whole_picture, 1.0);
            let sharp = plate.redrawn(shop, part, Output::Joined);
            let soft = shop.blurred(&sharp.picture.sheet, recipe.blur);
            plate = Self {
                picture: Region {
                    sheet: soft,
                    ..sharp.picture
                },
                ..sharp
            };
        }
        plate
    }

    /// The picture that was drawn before, with nothing left to do.
    pub fn joined(picture: Region, size: (f64, f64)) -> Self {
        Self {
            size,
            picture,
            block: 1.0,
            split: 0.0,
            sharpen: 0.0,
            glow: None,
            is_joined: true,
        }
    }

    /// With everything done that was still to do, so that it can be read as footage.
    pub fn done(self, shop: &mut Workshop, wanted: Rect) -> Self {
        if self.is_joined {
            return self;
        }
        let whole_picture = Rect::new(0.0, 0.0, self.size.0, self.size.1);
        let part = part_of(shop, wanted, whole_picture, 1.0);
        self.redrawn(shop, part, Output::Joined)
    }

    /// The part that was drawn, and where it lies in the picture.
    pub fn as_footage(&self) -> (Footage, Rect) {
        (Footage::of_sheet(&self.picture.sheet), self.picture.area())
    }

    pub fn sheets(&self) -> impl Iterator<Item = &Sheet> {
        let glow = self.glow.iter().map(|(region, _)| &region.sheet);
        glow.chain([&self.picture.sheet])
    }

    pub fn lay(&self, shop: &mut Workshop, onto: &Onto) {
        let values = Values {
            cover: onto.cover,
            finish: onto.finish,
            shift: pair(onto.shift),
            ..self.values()
        };
        let own = &self.picture.sheet.view;
        let glow = self
            .glow
            .as_ref()
            .map_or(own, |(region, _)| &region.sheet.view);
        shop.draw(&Draw {
            program: Program::Plate,
            values: &values,
            pictures: &[own, glow, onto.beside.unwrap_or(own)],
            volume: None,
            to: onto.to,
            format: WORKING,
            area: onto.area,
            before: onto.before,
            blend: onto.blend,
        });
    }

    fn plain(
        shop: &mut Workshop,
        footage: &Footage,
        recipe: &Recipe,
        grades: Option<&TextureView>,
        (size, wanted): ((f64, f64), Rect),
    ) -> Self {
        let whole_picture = Rect::new(0.0, 0.0, size.0, size.1);
        let picture = part_of(shop, wanted, whole_picture, recipe.block);
        let keyed = recipe.keyed(Finish::plain().to(Output::Apart));
        let has_blocks = recipe.block > 1.0;
        let place = footage::Place {
            to: &picture.sheet.view,
            area: whole(&picture.sheet),
            corner: picture.corner,
            before: Before::EMPTY,
            content: recipe.place,
            cover: Cover::of(whole_picture, 1.0),
        };
        let look = Look {
            is_mirrored: recipe.is_mirrored,
            finish: if has_blocks {
                keyed
            } else {
                recipe.graded(keyed)
            },
            grades: grades.filter(|_| !has_blocks),
            blend: Blend::Replace,
            ..Look::plain()
        };
        footage::draw_with(shop, footage, &place, &look);
        Self {
            is_joined: false,
            ..Self::joined(picture, size)
        }
    }

    /// Rows first and then columns, which reads far fewer pixels one after the other.
    fn in_blocks(self, shop: &mut Workshop, recipe: &Recipe, grades: Option<&TextureView>) -> Self {
        let area = self.picture.area();
        let block = recipe.block;
        let corner = ((area.x0 / block).floor(), (area.y0 / block).floor());
        let count = |to: f64, from: f64| ((to / block).ceil() - from) as u32;
        let size = (count(area.x1, corner.0), count(area.y1, corner.1));
        let across = Gathering {
            sides: (block, 1.0),
            corner: (corner.0, area.y0),
            size: (size.0, self.picture.sheet.size.1),
            finish: Finish::plain(),
        };
        let down = Gathering {
            sides: (1.0, block),
            corner,
            size,
            finish: recipe.graded(Finish::plain()),
        };
        let columns = Self {
            picture: self.gathered(shop, &across, None),
            size: ((self.size.0 / block).ceil(), self.size.1),
            ..self
        };
        Self {
            picture: columns.gathered(shop, &down, grades),
            size: self.size,
            block,
            ..columns
        }
    }

    /// The mean of each few pixels.
    fn gathered(
        &self,
        shop: &mut Workshop,
        gathering: &Gathering,
        grades: Option<&TextureView>,
    ) -> Region {
        let Gathering {
            sides,
            corner,
            size,
            finish,
        } = *gathering;
        let sheet = shop.lend((stepped(size.0), stepped(size.1)));
        let values = Values {
            finish,
            shift: pair(corner),
            sides: pair(sides),
            ..self.values()
        };
        let draw = Draw {
            program: Program::Blocks,
            values: &values,
            pictures: &[&self.picture.sheet.view],
            volume: None,
            to: &sheet.view,
            format: WORKING,
            area: [0, 0, size.0, size.1],
            before: Before::EMPTY,
            blend: Blend::Replace,
        };
        shop.draw_graded(&draw, grades);
        Region { sheet, corner }
    }

    fn redrawn(&self, shop: &mut Workshop, part: Region, output: Output) -> Self {
        let onto = Onto {
            to: &part.sheet.view,
            area: whole(&part.sheet),
            before: Before::EMPTY,
            blend: Blend::Replace,
            cover: Cover::of(Rect::new(0.0, 0.0, self.size.0, self.size.1), 1.0)
                .starting_at(part.corner),
            finish: Finish::plain().to(output),
            shift: part.corner,
            beside: None,
        };
        self.lay(shop, &onto);
        Self {
            is_joined: output == Output::Joined,
            ..Self::joined(part, self.size)
        }
    }

    /// The light around bright parts of an area, in half its size.
    fn glowing(&self, shop: &mut Workshop, glow: &GlowStep, area: Rect) -> Region {
        let half = |length: f64| (length / 2.0).ceil() as u32;
        let size = (half(area.width()), half(area.height()));
        let sheet = shop.lend(size);
        let corner = (area.x0, area.y0);
        let values = Values {
            shift: pair(corner),
            threshold: glow.threshold as f32,
            ..self.values()
        };
        shop.draw(&Draw {
            program: Program::Bright,
            values: &values,
            pictures: &[&self.picture.sheet.view],
            volume: None,
            to: &sheet.view,
            format: WORKING,
            area: whole(&sheet),
            before: Before::EMPTY,
            blend: Blend::Replace,
        });
        Region {
            sheet: shop.softened(&sheet, glow.sigma / 2.0, FINEST_LIGHT),
            corner,
        }
    }

    fn values(&self) -> Values {
        let glow = self.glow.as_ref();
        Values {
            finish: Finish::plain(),
            size: pair(self.size),
            corner: pair(self.picture.corner),
            glow_corner: glow.map_or([0.0; 2], |(region, _)| pair(region.corner)),
            block: self.block as f32,
            split: self.split as f32,
            sharpen: self.sharpen as f32,
            glow: glow.map_or(0.0, |(_, amount)| *amount) as f32,
            is_joined: u32::from(self.is_joined),
            ..Values::zeroed()
        }
    }
}

/// The values of a draw that lays down what lies on a picture, without it.
pub(super) fn overlay_values(cover: Cover, finish: Finish) -> impl Pod {
    Values {
        cover,
        finish,
        ..Values::zeroed()
    }
}

/// A sheet for what is wanted of a picture, or a bit more, from a multiple of `step` on.
fn part_of(shop: &mut Workshop, wanted: Rect, most: Rect, step: f64) -> Region {
    let along = |from: f64, to: f64, least: f64, most: f64| {
        let first = (from.clamp(least, most - 1.0) / step).floor() * step;
        let last = (to.clamp(first + 1.0, most) / step).ceil() * step;
        let length = stepped((last - first) as u32);
        (first, length.min((most - first).ceil() as u32))
    };
    let (x, width) = along(wanted.x0, wanted.x1, most.x0, most.x1);
    let (y, height) = along(wanted.y0, wanted.y1, most.y0, most.y1);
    Region {
        sheet: shop.lend((width, height)),
        corner: (x, y),
    }
}

fn pair((x, y): (f64, f64)) -> [f32; 2] {
    [x as f32, y as f32]
}

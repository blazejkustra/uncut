//! The noise of film grain, as SVG's feTurbulence makes it.

use half::f16;
use uncut_core::effects::{GRAIN_PATTERNS, grain_pattern};
use uncut_scene::kurbo::Rect;
use wgpu::{TextureUsages, TextureView};

use super::{Finish, Place, overlay};
use crate::Gpu;
use crate::cover::Cover;
use crate::footage::{self, Footage};
use crate::ground::whole;
use crate::passes::Before;
use crate::textures::{Sheet, Textures, WORKING};
use crate::workshop::Workshop;

const SIDE: usize = 256;
const CHANNELS: usize = 4;
/// A length this little over a whole number is that number.
const SNAP: f64 = 1e-3;
/// What red, green and blue count in a grey, as feColorMatrix has it.
const GREY: [f64; 3] = [0.213, 0.715, 0.072];

type Gradient = [f64; 2];

/// Lattices are made when a pattern is first seen, scaled grain while pictures show it.
#[derive(Default)]
pub(crate) struct Grain {
    lattices: [Option<TextureView>; GRAIN_PATTERNS],
    scaled: Vec<Scaled>,
}

/// The grain of a pattern at another size than the canvas has.
struct Scaled {
    pattern: usize,
    drawn: (u32, u32),
    sheet: Sheet,
    is_used: bool,
}

/// What a draw reads its grain from.
#[derive(Clone)]
pub(super) struct GrainSource {
    pub view: TextureView,
    pub is_lattice: bool,
}

impl Grain {
    pub fn begin(&mut self) {
        for scaled in &mut self.scaled {
            scaled.is_used = false;
        }
    }

    pub fn forget_unused(&mut self, textures: &mut Textures) {
        self.scaled.retain(|scaled| {
            if !scaled.is_used {
                textures.give_back(scaled.sheet.clone());
            }
            scaled.is_used
        });
    }

    pub fn clear(&mut self) {
        self.scaled.clear();
    }

    /// The grain for a frame of a clip that shows on `seen`. An export draws it at the canvas's size
    /// and scales it with everything else, which makes it finer and fainter.
    pub fn at(
        &mut self,
        shop: &mut Workshop,
        local: f64,
        seen: Rect,
        (across, down): (f64, f64),
    ) -> GrainSource {
        let pattern = grain_pattern(local);
        let lattice = self.lattice(&shop.gpu, pattern);
        if across == 1.0 && down == 1.0 {
            return GrainSource {
                view: lattice,
                is_lattice: true,
            };
        }
        let drawn = pixels((seen.width() / across, seen.height() / down));
        let size = pixels((seen.width(), seen.height()));
        let known = self.scaled.iter_mut().find(|scaled| {
            scaled.pattern == pattern && scaled.drawn == drawn && scaled.sheet.size == size
        });
        if let Some(known) = known {
            known.is_used = true;
            return GrainSource {
                view: known.sheet.view.clone(),
                is_lattice: false,
            };
        }
        let sheet = scaled(shop, &lattice, drawn, size);
        shop.textures.keep(&sheet);
        self.scaled.push(Scaled {
            pattern,
            drawn,
            sheet: sheet.clone(),
            is_used: true,
        });
        GrainSource {
            view: sheet.view,
            is_lattice: false,
        }
    }

    fn lattice(&mut self, gpu: &Gpu, pattern: usize) -> TextureView {
        self.lattices[pattern]
            .get_or_insert_with(|| upload(gpu, pattern as i64 + 1))
            .clone()
    }
}

fn pixels((width, height): (f64, f64)) -> (u32, u32) {
    let side = |length: f64| (length - SNAP).ceil().max(1.0) as u32;
    (side(width), side(height))
}

fn scaled(
    shop: &mut Workshop,
    lattice: &TextureView,
    drawn: (u32, u32),
    size: (u32, u32),
) -> Sheet {
    let full = shop.lend(drawn);
    let area = Rect::new(0.0, 0.0, drawn.0.into(), drawn.1.into());
    let place = Place {
        to: &full.view,
        area: whole(&full),
        corner: (0.0, 0.0),
        before: Before::EMPTY,
        cover: Cover::of(area, 1.0),
    };
    overlay(
        shop,
        &place,
        Finish::grain((area.width(), area.height())),
        Some(lattice),
    );
    let sheet = shop.lend(size);
    let content = Rect::new(0.0, 0.0, size.0.into(), size.1.into());
    let place = Place {
        to: &sheet.view,
        area: whole(&sheet),
        cover: Cover::of(content, 1.0),
        ..place
    };
    footage::draw(shop, &Footage::of_sheet(&full), &place.of_footage(content));
    sheet
}

fn upload(gpu: &Gpu, seed: i64) -> TextureView {
    let side = SIDE as u32;
    let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    let sheet = Sheet::new(&gpu.device, (side, side), WORKING, usage);
    let texels: Vec<u8> = lattice(seed)
        .into_iter()
        .flatten()
        .flat_map(|value| f16::from_f64(value).to_le_bytes())
        .collect();
    gpu.queue.write_texture(
        sheet.texture.as_image_copy(),
        &texels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(side * 8),
            rows_per_image: None,
        },
        sheet.texture.size(),
    );
    sheet.view
}

/// The gradients at each point, row by row: of the grey, then of the alpha.
fn lattice(seed: i64) -> Vec<[f64; 4]> {
    let mut random = Random(seed);
    let gradients: [Vec<Gradient>; CHANNELS] =
        std::array::from_fn(|_| (0..SIDE).map(|_| random.gradient()).collect());
    let mut order: Vec<usize> = (0..SIDE).collect();
    for last in (1..SIDE).rev() {
        order.swap(last, random.below(SIDE));
    }
    let points = (0..SIDE).flat_map(|row| (0..SIDE).map(move |column| (column, row)));
    points
        .map(|(column, row)| {
            let own = order[(order[column] + row) % SIDE];
            let grey = |axis: usize| -> f64 {
                let channels = GREY.iter().zip(&gradients);
                channels.map(|(share, all)| share * all[own][axis]).sum()
            };
            let alpha = gradients[CHANNELS - 1][own];
            [grey(0), grey(1), alpha[0], alpha[1]]
        })
        .collect()
}

/// The random numbers that the SVG standard asks for.
struct Random(i64);

impl Random {
    fn next(&mut self) -> i64 {
        const MOST: i64 = 2_147_483_647;
        const FACTOR: i64 = 16_807;
        self.0 = self.0 * FACTOR % MOST;
        self.0
    }

    fn below(&mut self, most: usize) -> usize {
        self.next() as usize % most
    }

    fn gradient(&mut self) -> Gradient {
        let side = SIDE as f64;
        let mut along = || self.below(2 * SIDE) as f64 / side - 1.0;
        let (x, y) = (along(), along());
        let length = x.hypot(y);
        if length == 0.0 {
            return [0.0; 2];
        }
        [x / length, y / length]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_random_numbers_are_those_of_the_standard() {
        let mut random = Random(1);
        let last = (0..10_000).map(|_| random.next()).last();
        assert_eq!(last, Some(1_043_618_065));
    }

    #[test]
    fn a_pattern_stays_for_two_frames_and_comes_back() {
        let patterns = [0.0, 1.9, 2.0, 11.0, 12.0, -3.0].map(grain_pattern);
        assert_eq!(patterns, [0, 0, 1, 5, 0, 0]);
    }
}

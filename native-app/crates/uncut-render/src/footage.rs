//! A decoded picture, scaled, turned and coloured in two draws.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use smallvec::SmallVec;
use uncut_media::{Alpha, Colour, Frame, PixelLayout, Rotation};
use uncut_scene::kurbo::Rect;
use wgpu::TextureView;

use crate::colour::{Reading, Tone};
use crate::cover::Cover;
use crate::effects::Finish;
use crate::ground::whole;
use crate::passes::{Area, Before, Blend, Draw, Program};
use crate::target::Planes;
use crate::textures::{Sheet, WORKING, stepped};
use crate::workshop::Workshop;

/// How far the bicubic curve reaches, in samples of the larger picture.
const REACH: f64 = 2.0;
/// Where the first colour sample lies in the stored picture, in its pixels: on the first column, as
/// H.264, HEVC and ProRes have it unless they say otherwise, and between the first two rows.
const FIRST_COLOUR: (f64, f64) = (0.5, 1.0);
/// Pixels from one colour sample to the next.
const COLOUR_SPACING: f64 = 2.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Values {
    cover: Cover,
    rows: [[f32; 4]; 3],
    zero: [f32; 4],
    content: [f32; 4],
    shown: [f32; 2],
    samples: [f32; 2],
    sited: [f32; 2],
    column: f32,
    row: f32,
    colour_row: f32,
    planes: u32,
    turns: u32,
    has_alpha: u32,
    is_premultiplied: u32,
    tone: u32,
    is_mirrored: u32,
    rest: u32,
    finish: Finish,
}

/// A decoded picture on the GPU, and how it is read.
#[derive(Clone)]
pub(crate) struct Footage {
    pub planes: Arc<Planes>,
    pub reading: Reading,
    pub rotation: Rotation,
    pub alpha: Alpha,
    pub mastering_peak: Option<f32>,
}

impl Footage {
    pub fn new(planes: Arc<Planes>, frame: &Frame) -> Self {
        Self {
            planes,
            reading: Reading::of(frame),
            rotation: frame.rotation,
            alpha: frame.alpha,
            mastering_peak: frame.mastering_peak,
        }
    }

    /// A premultiplied picture that was drawn before.
    pub fn of_sheet(sheet: &Sheet) -> Self {
        let layout = PixelLayout::Rgba16Float;
        let planes = Planes {
            layout,
            size: sheet.size,
            views: SmallVec::from_iter([sheet.view.clone()]),
            keep: None,
        };
        Self {
            planes: Arc::new(planes),
            reading: Reading::new(Colour::SRGB, layout, sheet.size.1),
            rotation: Rotation::None,
            alpha: Alpha::Premultiplied,
            mastering_peak: None,
        }
    }

    /// HDR is toned before it is scaled: between its own values, a bright edge would ring.
    pub fn toned_for(&self, shop: &mut Workshop, content: Rect) -> Option<Self> {
        let size = self.shown();
        let own = Rect::new(0.0, 0.0, size.0.into(), size.1.into());
        if !matches!(self.reading.tone, Tone::Hdr(_)) || content.size() == own.size() {
            return None;
        }
        let sheet = shop.lend(size);
        let place = Place {
            to: &sheet.view,
            area: whole(&sheet),
            corner: (0.0, 0.0),
            before: Before::EMPTY,
            content: own,
            cover: Cover::of(own, 1.0),
        };
        draw(shop, self, &place);
        Some(Self {
            alpha: Alpha::Opaque,
            ..Self::of_sheet(&sheet)
        })
    }

    /// The picture's size when it stands upright.
    pub fn shown(&self) -> (u32, u32) {
        self.upright(self.planes.size)
    }

    fn upright<T>(&self, (across, down): (T, T)) -> (T, T) {
        if self.rotation.swaps_sides() {
            (down, across)
        } else {
            (across, down)
        }
    }

    /// The colour samples as the picture is shown: how many there are, and where the first one lies.
    fn colours(&self) -> ((u32, u32), (f64, f64)) {
        let (width, height) = self.planes.size;
        let samples = (width.div_ceil(2), height.div_ceil(2));
        let (is_turned_across, is_turned_down) = match self.rotation {
            Rotation::None => (false, false),
            Rotation::Clockwise90 => (false, true),
            Rotation::Half => (true, true),
            Rotation::Clockwise270 => (true, false),
        };
        let first = (
            first_colour(width, samples.0, FIRST_COLOUR.0, is_turned_across),
            first_colour(height, samples.1, FIRST_COLOUR.1, is_turned_down),
        );
        (self.upright(samples), self.upright(first))
    }
}

/// Where the first colour sample lies along an axis, counted from the other end when it is turned.
fn first_colour(side: u32, samples: u32, first: f64, is_turned: bool) -> f64 {
    if is_turned {
        f64::from(side) - COLOUR_SPACING * f64::from(samples - 1) - first
    } else {
        first
    }
}

/// Where footage goes.
pub(crate) struct Place<'a> {
    pub to: &'a TextureView,
    /// The pixels of the target that may change.
    pub area: Area,
    /// The canvas pixel of the target's first pixel.
    pub corner: (f64, f64),
    pub before: Before,
    /// Where the whole picture lands, in pixels of the canvas texture.
    pub content: Rect,
    pub cover: Cover,
}

/// What is done to footage while it is laid down.
pub(crate) struct Look<'a> {
    pub is_mirrored: bool,
    pub finish: Finish,
    /// The clip's own colour table, for a finish that looks colours up.
    pub grades: Option<&'a TextureView>,
    /// The lattice of its grain, or a copy of what is beneath for a finish that mixes with it.
    pub beside: Option<&'a TextureView>,
    pub blend: Blend,
}

impl Look<'_> {
    pub fn plain() -> Self {
        Self {
            is_mirrored: false,
            finish: Finish::plain(),
            grades: None,
            beside: None,
            blend: Blend::Over,
        }
    }
}

pub(crate) fn draw(shop: &mut Workshop, footage: &Footage, place: &Place) {
    draw_with(shop, footage, place, &Look::plain());
}

pub(crate) fn draw_with(shop: &mut Workshop, footage: &Footage, place: &Place, look: &Look) {
    let [x, y, width, height] = place.area;
    if width == 0 || height == 0 || place.content.is_zero_area() {
        return;
    }
    let shown = footage.shown();
    let left = place.corner.0 + f64::from(x);
    let top = place.corner.1 + f64::from(y);
    let (samples, sited) = footage.colours();
    let seen = (top, top + f64::from(height));
    let whole = Samples {
        side: shown.1,
        count: shown.1,
        first: 0.5,
        spacing: 1.0,
    };
    let rows = whole.rows_for(place.content, seen);
    let colours = Samples {
        side: shown.1,
        count: samples.1,
        first: sited.1,
        spacing: COLOUR_SPACING,
    };
    let colour_rows = colours.rows_for(place.content, seen);
    let reading = footage.reading;
    let values = Values {
        cover: place.cover.starting_at(place.corner),
        rows: reading.rows,
        zero: reading.zero,
        content: [
            place.content.x0,
            place.content.y0,
            place.content.width(),
            place.content.height(),
        ]
        .map(|value| value as f32),
        shown: [shown.0 as f32, shown.1 as f32],
        samples: [samples.0 as f32, samples.1 as f32],
        sited: [sited.0 as f32, sited.1 as f32],
        column: left as f32,
        row: rows.0 as f32,
        colour_row: colour_rows.0 as f32,
        planes: planes_of(footage.planes.layout),
        turns: footage.rotation.degrees() / 90,
        has_alpha: u32::from(footage.alpha != Alpha::Opaque),
        is_premultiplied: u32::from(footage.alpha == Alpha::Premultiplied),
        tone: match reading.tone {
            Tone::Keep => 0,
            Tone::SmpteC => 1,
            Tone::Hdr(_) => 2,
        },
        is_mirrored: u32::from(look.is_mirrored),
        rest: 0,
        finish: look.finish,
    };
    let count = (rows.1 - rows.0).max(colour_rows.1 - colour_rows.0);
    let between = shop.lend((stepped(width), stepped(count)));
    let pictures: Vec<&TextureView> = footage.planes.views.iter().collect();
    shop.draw(&Draw {
        program: Program::FootageAcross,
        values: &values,
        pictures: &pictures,
        volume: None,
        to: &between.view,
        format: WORKING,
        area: [0, 0, width, count],
        before: Before::EMPTY,
        blend: Blend::Replace,
    });
    let table = match reading.tone {
        Tone::Hdr(hdr) => Some(shop.tables.of(&shop.gpu, hdr, footage.mastering_peak)),
        Tone::Keep | Tone::SmpteC => None,
    };
    let is_plain = look.finish.is_plain();
    let program = if is_plain {
        Program::FootageOnto
    } else {
        Program::FootageFinished
    };
    let between = &between.view;
    let pictures = [between, between, look.beside.unwrap_or(between)];
    let onto = Draw {
        program,
        values: &values,
        pictures: &pictures,
        volume: table.as_ref(),
        to: place.to,
        format: WORKING,
        area: place.area,
        before: place.before,
        blend: look.blend,
    };
    shop.draw_graded(&onto, look.grades);
}

/// The rows of a plane, and where they lie in the picture.
#[derive(Clone, Copy)]
struct Samples {
    /// The picture's height in pixels.
    side: u32,
    count: u32,
    /// Where the first one lies, and how far it is to the next, in pixels of the picture.
    first: f64,
    spacing: f64,
}

impl Samples {
    /// The first and the last row that these canvas rows are made of, the last one not included.
    fn rows_for(self, content: Rect, (top, bottom): (f64, f64)) -> (u32, u32) {
        let ratio = f64::from(self.side) / content.height();
        let reach = REACH * (ratio / self.spacing).max(1.0) + 1.0;
        let at = |canvas: f64| ((canvas - content.y0) * ratio - self.first) / self.spacing;
        let most = f64::from(self.count);
        let first = (at(top) - reach).floor().clamp(0.0, most - 1.0);
        let last = (at(bottom) + reach).ceil().clamp(first + 1.0, most);
        (first as u32, last as u32)
    }
}

fn planes_of(layout: PixelLayout) -> u32 {
    match layout {
        PixelLayout::Rgba8 | PixelLayout::Rgba16Float => 1,
        PixelLayout::Nv12 | PixelLayout::P010 => 2,
        PixelLayout::I420 | PixelLayout::I420P10 => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Samples = Samples {
        side: 2160,
        count: 2160,
        first: 0.5,
        spacing: 1.0,
    };
    const COLOURS: Samples = Samples {
        side: 2160,
        count: 1080,
        first: 1.0,
        spacing: 2.0,
    };

    #[test]
    fn only_the_rows_that_are_seen_are_read() {
        let content = Rect::new(0.0, -540.0, 1920.0, 1620.0);
        let (first, last) = WHOLE.rows_for(content, (0.0, 1080.0));
        assert!((530..540).contains(&first), "{first}");
        assert!((1620..1630).contains(&last), "{last}");
        let (first, last) = COLOURS.rows_for(content, (0.0, 1080.0));
        assert!((263..270).contains(&first), "{first}");
        assert!((810..816).contains(&last), "{last}");
        assert_eq!(WHOLE.rows_for(content, (-540.0, 1620.0)), (0, 2160));
    }

    #[test]
    fn a_picture_that_is_out_of_sight_still_has_a_row() {
        let content = Rect::new(0.0, 5000.0, 100.0, 5100.0);
        assert_eq!(WHOLE.rows_for(content, (0.0, 100.0)), (0, 1));
    }

    #[test]
    fn a_turned_picture_counts_its_colours_from_the_other_end() {
        assert_eq!(first_colour(1920, 960, 0.5, false), 0.5);
        assert_eq!(first_colour(1920, 960, 0.5, true), 1.5);
        assert_eq!(first_colour(1080, 540, 1.0, true), 1.0);
        assert_eq!(first_colour(1081, 541, 1.0, true), 0.0);
    }
}

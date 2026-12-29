//! Pictures as agents get them: encoded, and many of them on one sheet.

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder, ImageError};
use uncut_agent::hosts::{Grid, Picture as Encoded, Sheet};
use uncut_render::Picture;
use uncut_scene::{
    Color, Fill, FontName, Node, NodeContent, TextAlign, TextNode, TextStyle, TextWidth,
};

use super::Bench;

const JPEG_QUALITY: u8 = 88;
const BACKGROUND: Color = Color([
    0x16 as f32 / 255.0,
    0x16 as f32 / 255.0,
    0x1a as f32 / 255.0,
    1.0,
]);
const CAPTION: Color = Color([
    0xe8 as f32 / 255.0,
    0xe8 as f32 / 255.0,
    0xec as f32 / 255.0,
    1.0,
]);
/// Cells narrower than this have smaller captions.
const NARROW: u32 = 150;

pub fn jpeg(picture: &Picture) -> Result<Encoded, String> {
    let mut bytes = Vec::new();
    let encoder = JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY);
    write(
        encoder,
        &rgb_of(picture),
        picture.size,
        ExtendedColorType::Rgb8,
    )?;
    Ok(Encoded {
        kind: "image/jpeg",
        bytes,
    })
}

pub fn png(picture: &Picture) -> Result<Encoded, String> {
    let mut bytes = Vec::new();
    let encoder = PngEncoder::new(&mut bytes);
    write(
        encoder,
        &picture.rgba,
        picture.size,
        ExtendedColorType::Rgba8,
    )?;
    Ok(Encoded {
        kind: "image/png",
        bytes,
    })
}

fn write(
    encoder: impl ImageEncoder,
    pixels: &[u8],
    (width, height): (u32, u32),
    colours: ExtendedColorType,
) -> Result<(), String> {
    let written = encoder.write_image(pixels, width, height, colours);
    written.map_err(|error: ImageError| format!("the picture couldn't be encoded: {error}"))
}

/// Over black where the canvas is transparent.
pub fn rgb_of(picture: &Picture) -> Vec<u8> {
    let (pixels, _) = picture.rgba.as_chunks::<4>();
    let over_black = |[r, g, b, a]: &[u8; 4]| {
        [r, g, b].map(|channel| (u16::from(*channel) * u16::from(*a) / 255) as u8)
    };
    pixels.iter().flat_map(over_black).collect()
}

/// A sheet whose cells are filled one after another.
pub struct Filling {
    grid: Grid,
    picture: Picture,
    placed: u32,
}

impl Filling {
    /// With its captions and without its pictures.
    pub fn begin(bench: &mut Bench, sheet: &Sheet) -> Result<Self, String> {
        let captions = sheet.captions.iter().zip(0..);
        let captions = captions.map(|(text, place)| caption(&sheet.grid, place, text));
        let captions: Vec<_> = captions.collect();
        let drawn = bench
            .sketcher()?
            .draw(&captions, BACKGROUND, sheet.grid.size);
        Ok(Self {
            grid: sheet.grid.clone(),
            picture: drawn.map_err(|error| error.to_string())?,
            placed: 0,
        })
    }

    /// Puts a picture as big as a cell into the next one.
    pub fn add(&mut self, cell: &Picture) {
        let (left, top) = self.grid.corner(self.placed);
        self.placed += 1;
        let across = self.picture.size.0 as usize * 4;
        let rgb = rgb_of(cell);
        let rows = rgb.chunks_exact(cell.size.0 as usize * 3);
        for (row, line) in rows.enumerate() {
            let start = (top as usize + row) * across + left as usize * 4;
            let room = self.picture.rgba.get_mut(start..).unwrap_or_default();
            let (room, _) = room.as_chunks_mut::<4>();
            let (pixels, _) = line.as_chunks::<3>();
            for (to, [r, g, b]) in room.iter_mut().zip(pixels) {
                *to = [*r, *g, *b, 255];
            }
        }
    }

    pub fn finish(self) -> Result<Encoded, String> {
        jpeg(&self.picture)
    }
}

fn caption(grid: &Grid, place: u32, text: &str) -> Node {
    let (left, top) = grid.corner(place);
    let size = if grid.cell.0 < NARROW { 11.0 } else { 13.0 };
    let style = TextStyle {
        fonts: [FontName::named("DM Sans")].into(),
        size,
        weight: 600.0,
        italic: false,
        line_height: f64::from(Grid::CAPTION) / size,
        letter_spacing: 0.0,
        tabular: false,
        align: TextAlign::Left,
        width: TextWidth::Unbroken,
        max_lines: None,
    };
    let text = TextNode {
        text: text.into(),
        style,
        spans: [].into(),
        fill: Fill::Solid(CAPTION),
        stroke: None,
        shadow: None,
        panel: None,
        parts: Vec::new(),
    };
    Node {
        x: f64::from(left) + 2.0,
        y: f64::from(top + grid.cell.1),
        ..Node::new(NodeContent::Text(Box::new(text)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_lands_in_its_place() {
        let grid = Grid {
            columns: 2,
            rows: 1,
            cell: (4, 2),
            size: (4 * 2 + Grid::GAP * 3, 2 + Grid::CAPTION + Grid::GAP * 2),
        };
        let blank = |size: (u32, u32), level| Picture {
            size,
            rgba: vec![level; (size.0 * size.1 * 4) as usize],
        };
        let mut sheet = Filling {
            picture: blank(grid.size, 0),
            grid,
            placed: 1,
        };
        sheet.add(&blank((4, 2), 255));
        let (pixels, _) = sheet.picture.rgba.as_chunks::<4>();
        let across = sheet.picture.size.0 as usize;
        let lit = pixels
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[0] == 255);
        let lit: Vec<_> = lit.map(|(at, _)| (at % across, at / across)).collect();
        assert_eq!((lit.len(), lit[0], lit[7]), (8, (16, 6), (19, 7)));
    }

    #[test]
    fn what_shows_through_is_black() {
        let picture = Picture {
            size: (2, 1),
            rgba: vec![200, 100, 0, 255, 200, 100, 50, 0],
        };
        assert_eq!(rgb_of(&picture), [200, 100, 0, 0, 0, 0]);
    }
}

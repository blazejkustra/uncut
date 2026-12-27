//! The commands of a text: its panels, its shadow, and its letters part by part.

use std::ops::Range;
use std::sync::Arc;

use kurbo::{Affine, Point, Rect, Vec2};

use crate::draw::{Command, Geometry, Letters, Paint, PictureSource};
use crate::looks::together;
use crate::node::{Color, Fill};
use crate::on_pixels::Grid;
use crate::resolve::{Resolver, scale_of, turn};
use crate::text::{Laid, PanelRect, PlacedGlyph, Run, TextNode, TextPart};

impl Resolver {
    pub(crate) fn add_text(
        &mut self,
        node: &TextNode,
        place: Affine,
        grid: Grid,
        out: &mut Vec<Command>,
    ) {
        let laid = self.text.lay_out(node);
        if let Some(panel) = &node.panel {
            out.extend(
                laid.panels
                    .iter()
                    .map(|rect| grid.panel(rect, place))
                    .map(|rect| panel_command(&rect, panel.fill.clone(), place)),
            );
        }
        for (span, rect) in &laid.markers {
            if let Some(marker) = node.spans[*span].marker {
                let rect = grid.panel(rect, place);
                out.push(panel_command(&rect, Fill::Solid(marker.color), place));
            }
        }
        if let Some(shadow) = node.shadow.filter(|shadow| shadow.color.0[3] > 0.0) {
            let moved = place * Affine::translate((shadow.x, shadow.y));
            let shade = Shade::Flat(Color([
                shadow.color.0[0],
                shadow.color.0[1],
                shadow.color.0[2],
                1.0,
            ]));
            let letters = self.all_letters(node, &laid, moved, grid, shade);
            let opacity = f64::from(shadow.color.0[3]);
            let sigma = shadow.blur / 2.0 * scale_of(place);
            out.extend(together(letters, opacity, sigma));
        }
        out.extend(self.all_letters(node, &laid, place, grid, Shade::Own));
        for (span, rect) in &laid.strikes {
            let own = node.spans[*span].color.map(Fill::Solid);
            out.push(Command::Fill {
                geometry: Geometry::Rect(grid.edges(*rect, place)),
                place,
                paint: Paint {
                    fill: own.unwrap_or_else(|| node.fill.clone()),
                    area: Rect::new(0.0, 0.0, laid.size[0], laid.size[1]),
                },
            });
        }
    }

    fn all_letters(
        &mut self,
        node: &TextNode,
        laid: &Arc<Laid>,
        place: Affine,
        grid: Grid,
        shade: Shade,
    ) -> Vec<Command> {
        let pieces = pieces_of(node, laid);
        // Browsers cast the shadow of the letters without their strokes.
        let layers: &[bool] = match shade {
            Shade::Own => &[true, false],
            Shade::Flat(_) => &[false],
        };
        let mut out = Vec::new();
        // Letters of one word may lie in several runs, but arrive as one.
        for piece in pieces
            .chunk_by(|a, b| a.part.is_some() && a.part == b.part && a.line(laid) == b.line(laid))
        {
            let part = piece[0].part.map(|index| &node.parts[index]);
            let opacity = part.map_or(1.0, |part| part.opacity);
            if opacity <= 0.0 || part.is_some_and(|part| part.scale == 0.0) {
                continue;
            }
            let grid = if part.is_some_and(|part| part.is_on_pixels && part.is_posed()) {
                grid.kept()
            } else {
                grid
            };
            let place = part.map_or(place, |part| {
                place * part_place(part, piece, laid, &|corner| grid.onto_pixel(corner, place))
            });
            let line = &laid.lines[piece[0].line(laid)];
            let size = f64::from(laid.runs[piece[0].run].size);
            let (place, is_on_quarters) = grid.line(line, size, place);
            let mut commands = Vec::new();
            for &stroke in layers {
                for piece in piece {
                    let letters = Letters {
                        laid: Arc::clone(laid),
                        run: piece.run,
                        glyphs: piece.glyphs.clone(),
                        is_on_quarters,
                    };
                    self.add_piece(
                        node,
                        letters,
                        piece.part,
                        place,
                        shade,
                        stroke,
                        &mut commands,
                    );
                }
            }
            out.extend(together(commands, opacity, 0.0));
        }
        out
    }

    #[expect(clippy::too_many_arguments, reason = "one step of the loop above")]
    fn add_piece(
        &mut self,
        node: &TextNode,
        letters: Letters,
        part: Option<usize>,
        place: Affine,
        shade: Shade,
        is_stroke: bool,
        out: &mut Vec<Command>,
    ) {
        let laid = &letters.laid;
        let run = &laid.runs[letters.run];
        if run.has_pictures {
            if !is_stroke {
                self.add_pictures(run, &run.glyphs[letters.glyphs.clone()], place, out);
            }
            return;
        }
        let stroke = node.stroke.as_ref().filter(|_| is_stroke);
        if is_stroke && stroke.is_none() {
            return;
        }
        let own = match (stroke, part.and_then(|part| node.parts[part].color)) {
            (Some(stroke), _) => stroke.fill.clone(),
            (None, Some(color)) => Fill::Solid(color),
            (None, None) => fill_of(node, run),
        };
        let area = Rect::new(0.0, 0.0, laid.size[0], laid.size[1]);
        out.push(Command::Letters {
            letters,
            place,
            paint: Paint {
                fill: match shade {
                    Shade::Own => own,
                    Shade::Flat(color) => Fill::Solid(color),
                },
                area,
            },
            stroke: stroke.map(|stroke| stroke.width),
        });
    }

    fn add_pictures(
        &mut self,
        run: &Run,
        glyphs: &[PlacedGlyph],
        place: Affine,
        out: &mut Vec<Command>,
    ) {
        for glyph in glyphs {
            let Some(bitmap) = self.bitmaps.of(&run.font, glyph.id) else {
                continue;
            };
            let to_letter = Affine::translate((f64::from(glyph.x), f64::from(glyph.y)))
                * Affine::scale(f64::from(run.size));
            out.push(Command::Picture {
                rect: bitmap.place,
                source: PictureSource::Bitmap(bitmap),
                radius: 0.0,
                place: place * to_letter,
                opacity: 1.0,
            });
        }
    }
}

/// The colours of the text, or one for all of it.
#[derive(Clone, Copy)]
enum Shade {
    Own,
    Flat(Color),
}

/// Letters of one run that belong to the same part.
struct Piece {
    run: usize,
    glyphs: Range<usize>,
    part: Option<usize>,
}

impl Piece {
    fn line(&self, laid: &Laid) -> usize {
        laid.runs[self.run].line
    }
}

fn pieces_of(node: &TextNode, laid: &Laid) -> Vec<Piece> {
    let part_at = |glyph: &PlacedGlyph| {
        let byte = glyph.byte as usize;
        node.parts
            .iter()
            .position(|part| part.range.contains(&byte))
    };
    let mut pieces = Vec::new();
    for (run, letters) in laid.runs.iter().enumerate() {
        let mut from = 0;
        for piece in letters.glyphs.chunk_by(|a, b| part_at(a) == part_at(b)) {
            pieces.push(Piece {
                run,
                glyphs: from..from + piece.len(),
                part: part_at(&piece[0]),
            });
            from += piece.len();
        }
    }
    pieces
}

/// A part grows about the middle of the box it takes in its line. Browsers lay the corner of a box
/// that is scaled or turned on a whole canvas pixel.
fn part_place(
    part: &TextPart,
    pieces: &[Piece],
    laid: &Laid,
    onto_pixel: &dyn Fn(Point) -> Vec2,
) -> Affine {
    let glyphs = pieces
        .iter()
        .flat_map(|piece| &laid.runs[piece.run].glyphs[piece.glyphs.clone()]);
    let edges = glyphs.map(|glyph| (glyph.x, glyph.x + glyph.advance));
    let (left, right) = edges.fold((f32::MAX, f32::MIN), |(left, right), (from, to)| {
        (left.min(from), right.max(to))
    });
    let line = &laid.lines[pieces[0].line(laid)];
    let middle = Vec2::new(f64::from(left + right) / 2.0, line.top + line.height / 2.0);
    let onto_pixels = if part.is_posed() {
        onto_pixel(Point::new(f64::from(left), line.top))
    } else {
        Vec2::ZERO
    };
    Affine::translate(middle + onto_pixels + Vec2::from((part.shift[0], part.shift[1])))
        * turn(part.rotate)
        * Affine::scale(part.scale)
        * Affine::translate(-middle)
}

fn fill_of(node: &TextNode, run: &Run) -> Fill {
    let own = run.span.and_then(|span| node.spans[span].color);
    own.map_or_else(|| node.fill.clone(), Fill::Solid)
}

fn panel_command(panel: &PanelRect, fill: Fill, place: Affine) -> Command {
    let geometry = if panel.radius > 0.0 {
        Geometry::Rounded(panel.rect, [panel.radius; 4])
    } else {
        Geometry::Rect(panel.rect)
    };
    Command::Fill {
        geometry,
        place,
        paint: Paint {
            fill,
            area: panel.rect,
        },
    }
}

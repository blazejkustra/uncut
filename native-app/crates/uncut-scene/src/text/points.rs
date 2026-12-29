//! Points spread evenly inside the letters of a text.

use kurbo::{Affine, BezPath, PathEl, Point};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::OutlinePen;
use skrifa::{FontRef, GlyphId, MetadataProvider as _};

use super::{Laid, PlacedGlyph, Run};
use crate::pieces::Random;

/// Lines per letter height that a first count of the area takes.
const COUNTING_LINES: f64 = 24.0;
const FLATNESS: f64 = 0.1;

/// A stretch of a horizontal line that lies inside a letter.
struct Stretch {
    y: f64,
    from: f64,
    to: f64,
}

struct Edge {
    top: Point,
    bottom: Point,
    /// 1 when the outline goes down here, -1 when it goes up.
    turn: i32,
}

/// From the middle of the text's box, line by line.
pub(crate) fn points_in(laid: &Laid, count: usize, seed: u32) -> Vec<[f64; 2]> {
    let edges = edges_of(laid);
    let size = laid.runs.iter().map(|run| f64::from(run.size));
    let step = size.fold(0.0, f64::max) / COUNTING_LINES;
    if count == 0 || edges.is_empty() || step <= 0.0 {
        return Vec::new();
    }
    let length = |stretches: &[Stretch]| -> f64 {
        stretches
            .iter()
            .map(|stretch| stretch.to - stretch.from)
            .sum()
    };
    let area = length(&stretches(&edges, step)) * step;
    let stretches = stretches(&edges, (area / count as f64).sqrt());
    let each = length(&stretches) / count as f64;
    let middle = [laid.size[0] / 2.0, laid.size[1] / 2.0];
    let mut random = Random::new(seed);
    let mut points = Vec::with_capacity(count);
    let mut passed = 0.0;
    for stretch in &stretches {
        let end = passed + stretch.to - stretch.from;
        while points.len() < count {
            let at = (points.len() as f64 + 0.5) * each;
            if at >= end {
                break;
            }
            let nudge = [random.next(), random.next()].map(|share| (share - 0.5) * each * 0.7);
            let x = (stretch.from + at - passed + nudge[0]).clamp(stretch.from, stretch.to);
            points.push([x - middle[0], stretch.y + nudge[1] - middle[1]]);
        }
        passed = end;
    }
    points
}

fn stretches(edges: &[Edge], step: f64) -> Vec<Stretch> {
    let top = edges.iter().map(|edge| edge.top.y).fold(f64::MAX, f64::min);
    let bottom = edges
        .iter()
        .map(|edge| edge.bottom.y)
        .fold(f64::MIN, f64::max);
    let lines = ((bottom - top) / step).ceil() as usize;
    let mut stretches = Vec::new();
    for line in 0..lines {
        let y = top + (line as f64 + 0.5) * step;
        let mut crossings: Vec<(f64, i32)> = edges
            .iter()
            .filter(|edge| edge.top.y <= y && y < edge.bottom.y)
            .map(|edge| {
                let share = (y - edge.top.y) / (edge.bottom.y - edge.top.y);
                (
                    uncut_maths::mix(edge.top.x, edge.bottom.x, share),
                    edge.turn,
                )
            })
            .collect();
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        for pair in crossings.windows(2) {
            winding += pair[0].1;
            if winding != 0 && pair[1].0 > pair[0].0 {
                stretches.push(Stretch {
                    y,
                    from: pair[0].0,
                    to: pair[1].0,
                });
            }
        }
    }
    stretches
}

fn edges_of(laid: &Laid) -> Vec<Edge> {
    let mut edges = Vec::new();
    for run in laid.runs.iter().filter(|run| !run.has_pictures) {
        let mut last = Point::ZERO;
        let mut start = Point::ZERO;
        kurbo::flatten(outline_of(run, &run.glyphs), FLATNESS, |element| {
            let to = match element {
                PathEl::MoveTo(to) => {
                    (last, start) = (to, to);
                    return;
                }
                PathEl::LineTo(to) => to,
                _ => start,
            };
            edges.extend(edge(last, to));
            last = to;
        });
    }
    edges
}

fn edge(from: Point, to: Point) -> Option<Edge> {
    let (top, bottom, turn) = if from.y < to.y {
        (from, to, 1)
    } else {
        (to, from, -1)
    };
    (from.y != to.y).then_some(Edge { top, bottom, turn })
}

/// Letters of a run where they stand. Empty for a font that can't be read.
pub(crate) fn outline_of(run: &Run, letters: &[PlacedGlyph]) -> BezPath {
    let mut outline = BezPath::new();
    let Ok(font) = FontRef::from_index(run.font.data.as_ref(), run.font.index) else {
        return outline;
    };
    let coords: Vec<_> = run
        .coords
        .iter()
        .map(|coord| NormalizedCoord::from_bits(*coord))
        .collect();
    let glyphs = font.outline_glyphs();
    for placed in letters {
        let mut pen = Pen(BezPath::new());
        let settings = (Size::new(run.size), LocationRef::new(&coords));
        let glyph = glyphs.get(GlyphId::new(placed.id));
        if glyph.is_some_and(|glyph| glyph.draw(settings, &mut pen).is_ok()) {
            let lean = Affine::new([1.0, 0.0, run.skew, 1.0, 0.0, 0.0]);
            let place = Affine::translate((f64::from(placed.x), f64::from(placed.y)));
            outline.extend((place * Affine::FLIP_Y * lean) * pen.0);
        }
    }
    outline
}

struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((x, y));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to((cx, cy), (x, y));
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.curve_to((ax, ay), (bx, by), (x, y));
    }

    fn close(&mut self) {
        self.0.close_path();
    }
}

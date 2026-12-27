//! Moves lines of letters and boxes from between canvas pixels onto them, the way browsers do.

use kurbo::{Affine, Point, Rect, Vec2};

use crate::node::{Node, NodeContent};
use crate::text::{Line, PanelRect};

/// Places that differ by less than this are the same.
const EXACT: f64 = 1e-6;
/// Browsers draw larger letters as shapes, which lie anywhere.
const LARGEST: f64 = 128.0;

/// The pixels that a node keeps to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    is_kept: bool,
    /// A text that keeps to them on its own has its top on a whole pixel, and its lines on the
    /// nearest. In a drawing a line stands on the pixel above.
    is_own_text: bool,
    /// Where they lie on the canvas. A node that is shifted, scaled or turned takes them along.
    pixels: Affine,
}

impl Grid {
    pub(crate) const NONE: Self = Self {
        is_kept: false,
        is_own_text: false,
        pixels: Affine::IDENTITY,
    };

    /// The same pixels for something that keeps to them on its own.
    pub(crate) fn kept(self) -> Self {
        Self {
            is_kept: true,
            ..self
        }
    }

    /// For what is in a node, and the node's place with its box on the pixels around it.
    pub(crate) fn within(
        self,
        node: &Node,
        at: [f64; 2],
        size: [f64; 2],
        parent: Affine,
        place: Affine,
    ) -> (Self, Affine) {
        let is_own_text = node.is_on_pixels && matches!(node.content, NodeContent::Text(_));
        let grid = Self {
            is_kept: self.is_kept || node.is_on_pixels,
            is_own_text,
            ..self
        };
        if node.tilt.is_some() {
            let pixels = Affine::IDENTITY;
            return (Self { pixels, ..grid }, place);
        }
        let is_posed = node.scale != [1.0; 2] || node.rotate != 0.0 || node.skew_x != 0.0;
        let is_shifted = node.shift != [0.0; 2];
        if !grid.is_kept || !(is_posed || is_shifted || is_own_text) {
            return (grid, place);
        }
        let corner = Vec2::new(
            at[0] - node.anchor[0] * size[0],
            at[1] - node.anchor[1] * size[1],
        );
        let corner = self.pixels.inverse() * parent * corner.to_point();
        let whole = Vec2::new(nearest(corner.x), nearest(corner.y));
        let between = corner.to_vec2() - whole;
        let rest = match (is_posed, is_own_text) {
            (true, _) => Vec2::ZERO,
            (false, true) => Vec2::new(between.x, 0.0),
            (false, false) => between,
        };
        let around = self.pixels * Affine::translate(corner.to_vec2());
        let pixels = self.pixels * Affine::translate(whole) * around.inverse() * place;
        let within = Self { pixels, ..grid };
        (within, pixels * Affine::translate(rest))
    }

    /// The place of a line of letters `size` pixels tall, up or down by less than a pixel, and
    /// whether each of them stands on a quarter of a pixel too.
    pub(crate) fn line(self, line: &Line, size: f64, place: Affine) -> (Affine, bool) {
        if !self.is_kept {
            return (place, false);
        }
        let place = self.offset(place).map_or(place, |offset| {
            let block = nearest(offset.y) - offset.y;
            let baseline = if self.is_own_text {
                nearest(line.exact_baseline)
            } else {
                (line.exact_baseline + EXACT).floor()
            };
            place * Affine::translate((0.0, block + baseline - line.baseline))
        });
        let [across, down_across, across_down, down, _, top] = place.as_coeffs();
        let is_level = down_across == 0.0 && across_down == 0.0 && across > 0.0 && down > 0.0;
        if !is_level || size * down > LARGEST {
            return (place, false);
        }
        let stands_at = down * line.baseline + top;
        let up = Vec2::new(0.0, nearest(stands_at) - stands_at);
        (place.then_translate(up), !self.is_own_text)
    }

    pub(crate) fn panel(self, panel: &PanelRect, place: Affine) -> PanelRect {
        PanelRect {
            rect: self.edges(panel.rect, place),
            ..*panel
        }
    }

    /// A box in the node's own pixels, with edges between whole ones.
    pub(crate) fn edges(self, area: Rect, place: Affine) -> Rect {
        let Some(offset) = self.offset(place) else {
            return area;
        };
        let onto = |edge: f64, offset: f64| nearest(edge + offset) - offset;
        Rect::new(
            onto(area.x0, offset.x),
            onto(area.y0, offset.y),
            onto(area.x1, offset.x),
            onto(area.y1, offset.y),
        )
    }

    /// The same box with only its corner between pixels: drawings keep their size.
    pub(crate) fn corner(self, area: Rect, place: Affine) -> Rect {
        self.edges(area, place).with_size(area.size())
    }

    /// How far a node lies from the pixels, `None` when nothing in it is moved onto them.
    fn offset(self, place: Affine) -> Option<Vec2> {
        if !self.is_kept {
            return None;
        }
        let [across, b, c, down, x, y] = (self.pixels.inverse() * place).as_coeffs();
        let gaps = [across - 1.0, b, c, down - 1.0];
        let is_level = gaps.iter().all(|gap| gap.abs() <= EXACT);
        is_level.then_some(Vec2::new(x, y))
    }

    /// How far a place in a node is from the whole pixel next to it.
    pub(crate) fn onto_pixel(self, corner: Point, place: Affine) -> Vec2 {
        let Some(offset) = self.offset(place) else {
            return Vec2::ZERO;
        };
        let corner = corner.to_vec2() + offset;
        Vec2::new(nearest(corner.x), nearest(corner.y)) - corner
    }
}

fn nearest(place: f64) -> f64 {
    (place + 0.5 + EXACT).floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEPT: Grid = Grid {
        is_kept: true,
        ..Grid::NONE
    };
    const PLACE: Affine = Affine::new([1.0, 0.0, 0.0, 1.0, 0.25, 10.75]);
    const SIZE: [f64; 2] = [4.0, 6.0];

    fn line(exact_baseline: f64) -> Line {
        Line {
            text: 0..1,
            x: 0.0,
            top: 0.0,
            baseline: exact_baseline.round(),
            exact_baseline,
            width: 10.0,
            height: 20.0,
        }
    }

    fn within(node: &Node, at: [f64; 2]) -> (Grid, Affine) {
        let pivot = (node.anchor[0] * SIZE[0], node.anchor[1] * SIZE[1]);
        let place = Affine::translate((at[0] + node.shift[0], at[1] + node.shift[1]))
            * Affine::scale(node.scale[0])
            * Affine::translate(pivot).inverse();
        KEPT.within(node, at, SIZE, Affine::IDENTITY, place)
    }

    fn assert_near(is: Rect, wanted: [f64; 4]) {
        let gaps = [
            is.x0 - wanted[0],
            is.y0 - wanted[1],
            is.x1 - wanted[2],
            is.y1 - wanted[3],
        ];
        assert!(gaps.iter().all(|gap| gap.abs() < 1e-4), "{is:?}");
    }

    #[test]
    fn a_line_stands_on_a_whole_pixel() {
        let stands_at = |exact: f64, place: Affine| {
            let line = line(exact);
            let (place, _) = KEPT.line(&line, 20.0, place);
            (place * Point::new(0.0, line.baseline)).y
        };
        assert_eq!(stands_at(20.0, PLACE), 31.0);
        assert_eq!(stands_at(20.7, PLACE), 31.0);
    }

    #[test]
    fn a_large_letter_only_keeps_to_the_pixels_of_its_node() {
        let grown = Affine::translate((0.0, 3.0)) * Affine::scale(1.3);
        let grid = Grid {
            pixels: grown,
            ..KEPT
        };
        let stands_at = |size: f64| {
            let (place, is_on_quarters) = grid.line(&line(21.0), size, grown);
            assert_eq!(is_on_quarters, size < 100.0);
            (place * Point::new(0.0, 21.0)).y
        };
        assert!((stands_at(20.0) - 30.0).abs() < 1e-9);
        assert!((stands_at(120.0) - 30.3).abs() < 1e-9);
    }

    #[test]
    fn a_box_has_edges_between_pixels_and_a_drawing_its_corner() {
        let area = Rect::new(0.0, 0.0, 10.5, 1.5);
        assert_eq!(KEPT.edges(area, PLACE), Rect::new(-0.25, 0.25, 10.75, 1.25));
        assert_eq!(
            KEPT.corner(area, PLACE),
            Rect::new(-0.25, 0.25, 10.25, 1.75)
        );
    }

    #[test]
    fn what_is_turned_or_not_asked_for_stays() {
        let turned = Affine::rotate(0.1) * PLACE;
        let area = Rect::new(0.0, 0.0, 10.5, 1.5);
        assert_eq!(KEPT.line(&line(20.0), 20.0, turned), (turned, false));
        assert_eq!(KEPT.edges(area, turned), area);
        assert_eq!(Grid::NONE.edges(area, PLACE), area);
        assert_eq!(Grid::NONE.line(&line(20.0), 20.0, PLACE), (PLACE, false));
    }

    #[test]
    fn a_box_that_grows_takes_its_pixels_along() {
        let grown = Node {
            anchor: [0.5, 0.5],
            scale: [2.0; 2],
            ..Node::group(Vec::new())
        };
        let (grid, place) = within(&grown, [10.3, 20.0]);
        let area = grid.edges(Rect::new(0.0, 0.0, SIZE[0], SIZE[1]), place);
        assert_near(area, [0.0, 0.0, 4.0, 6.0]);
        assert_near(place.transform_rect_bbox(area), [6.0, 14.0, 14.0, 26.0]);
    }

    #[test]
    fn a_box_that_is_shifted_lies_between_pixels() {
        let shifted = Node {
            shift: [0.0, 1.5],
            ..Node::group(Vec::new())
        };
        let (grid, place) = within(&shifted, [10.3, 20.4]);
        let area = grid.edges(Rect::new(0.0, 0.0, SIZE[0], SIZE[1]), place);
        assert_near(place.transform_rect_bbox(area), [10.0, 21.5, 14.0, 27.5]);
    }

    #[test]
    fn the_corner_of_a_box_in_a_node_goes_to_the_nearest_pixel() {
        let corner = Point::new(0.5, 0.5);
        assert_eq!(KEPT.onto_pixel(corner, PLACE), Vec2::new(0.25, -0.25));
        assert_eq!(Grid::NONE.onto_pixel(corner, PLACE), Vec2::ZERO);
        let turned = PLACE * Affine::rotate(0.1);
        assert_eq!(KEPT.onto_pixel(corner, turned), Vec2::ZERO);
    }
}

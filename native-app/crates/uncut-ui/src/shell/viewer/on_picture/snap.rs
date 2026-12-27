//! The lines of the picture that a dragged box sticks to.

use uncut_core::clip_box::Rect;

use super::shape::{Grip, Manner, Shape};

/// A line across the whole picture, at this place in canvas pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Guide {
    Upright(f64),
    Level(f64),
}

/// The places on one axis that edges and middles stick to.
#[derive(Clone, Debug, Default, PartialEq)]
struct Places {
    /// The middle of the picture, which a middle takes before any other line.
    centre: f64,
    any: Vec<f64>,
    /// For middles only.
    middles: Vec<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lines {
    across: Places,
    down: Places,
    /// How near is near enough, in canvas pixels.
    reach: f64,
}

impl Places {
    fn of(length: f64, margin: f64) -> Self {
        Self {
            centre: length / 2.0,
            any: vec![0.0, length / 2.0, length, margin, length - margin],
            middles: vec![length / 3.0, length * 2.0 / 3.0],
        }
    }

    fn add(&mut self, start: f64, length: f64) {
        self.any
            .extend([start, start + length / 2.0, start + length]);
    }

    /// The way to the nearest line and the line.
    fn nearest(&self, at: f64, is_middle: bool, reach: f64) -> Option<(f64, f64)> {
        let middles = self.middles.iter().filter(|_| is_middle);
        let ways = self
            .any
            .iter()
            .chain(middles)
            .map(|line| (line - at, *line));
        let near = ways.filter(|(way, _)| way.abs() <= reach);
        near.min_by(|one, other| one.0.abs().total_cmp(&other.0.abs()))
    }

    /// The nearest line to either end or the middle of a stretch.
    fn nearest_to(&self, start: f64, length: f64, reach: f64) -> Option<(f64, f64)> {
        let to_centre = self.centre - start - length / 2.0;
        if to_centre.abs() <= reach {
            return Some((to_centre, self.centre));
        }
        let parts = [
            (start, false),
            (start + length / 2.0, true),
            (start + length, false),
        ];
        let ways = parts
            .into_iter()
            .filter_map(|(at, is_middle)| self.nearest(at, is_middle, reach));
        ways.min_by(|one, other| one.0.abs().total_cmp(&other.0.abs()))
    }
}

impl Lines {
    pub fn new(canvas: (f64, f64), margin: f64, reach: f64) -> Self {
        Self {
            across: Places::of(canvas.0, margin),
            down: Places::of(canvas.1, margin),
            reach,
        }
    }

    /// The edges and the middle of another item.
    pub fn beside(mut self, area: Rect) -> Self {
        self.across.add(area.x, area.w);
        self.down.add(area.y, area.h);
        self
    }

    /// What to add to a move of a box so that it sticks, and to what.
    pub fn pull(&self, area: Rect) -> ((f64, f64), Vec<Guide>) {
        let across = self.across.nearest_to(area.x, area.w, self.reach);
        let down = self.down.nearest_to(area.y, area.h, self.reach);
        let guides = [
            across.map(|(_, line)| Guide::Upright(line)),
            down.map(|(_, line)| Guide::Level(line)),
        ];
        let way = |pull: Option<(f64, f64)>| pull.map_or(0.0, |(way, _)| way);
        (
            (way(across), way(down)),
            guides.into_iter().flatten().collect(),
        )
    }

    /// A box pulled at a handle, whose pulled sides stick. Sides that lie aslant don't.
    pub fn size(
        &self,
        from: &Shape,
        pulled: Shape,
        grip: Grip,
        manner: Manner,
    ) -> (Shape, Vec<Guide>) {
        if pulled.turn != 0.0 {
            return (pulled, Vec::new());
        }
        let (x, y) = pulled.at(grip);
        let across = (grip.0 != 0).then_some(&self.across);
        let across = across.and_then(|places| places.nearest(x, false, self.reach));
        let down = (grip.1 != 0).then_some(&self.down);
        let down = down.and_then(|places| places.nearest(y, false, self.reach));
        let both = if manner.from_middle { 2.0 } else { 1.0 };
        let wider = across.map(|(way, _)| both * way * f64::from(grip.0));
        let higher = down.map(|(way, _)| both * way * f64::from(grip.1));
        let (w, h) = (pulled.area.w, pulled.area.h);
        let upright = across.map(|(_, line)| Guide::Upright(line));
        let level = down.map(|(_, line)| Guide::Level(line));
        let fixed = Shape::fixed(grip, manner);
        if !grip.is_corner() || manner.is_free {
            let size = (w + wider.unwrap_or(0.0), h + higher.unwrap_or(0.0));
            let guides = [upright, level].into_iter().flatten().collect();
            return (from.sized(size, fixed), guides);
        }
        let ways = [
            wider.map(|by| ((w + by) / w, by.abs(), upright)),
            higher.map(|by| ((h + by) / h, by.abs(), level)),
        ];
        let nearest = ways
            .into_iter()
            .flatten()
            .min_by(|one, other| one.1.total_cmp(&other.1));
        match nearest {
            Some((grown, _, guide)) => (
                from.sized((w * grown, h * grown), fixed),
                guide.into_iter().collect(),
            ),
            None => (pulled, Vec::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn a_box_sticks_with_its_nearest_edge_or_middle() {
        let lines = Lines::new((1920.0, 1080.0), 72.0, 8.0);
        let (by, guides) = lines.pull(area(857.0, 300.0, 200.0, 100.0));
        assert_eq!(by, (3.0, 0.0));
        assert_eq!(guides, [Guide::Upright(960.0)]);
        let (by, guides) = lines.pull(area(66.0, 904.0, 200.0, 100.0));
        assert_eq!(by, (6.0, 4.0));
        assert_eq!(guides, [Guide::Upright(72.0), Guide::Level(1008.0)]);
        let beside = lines.beside(area(400.0, 200.0, 300.0, 300.0));
        assert_eq!(beside.pull(area(703.0, 20.0, 100.0, 20.0)).0, (-3.0, 0.0));
    }

    #[test]
    fn a_pulled_corner_reaches_a_line_and_keeps_the_shape() {
        let lines = Lines::new((1920.0, 1080.0), 72.0, 8.0);
        let from = Shape {
            area: area(960.0, 540.0, 400.0, 200.0),
            turn: 0.0,
        };
        let manner = Manner::default();
        let pulled = from.pulled(Grip(1, 1), (555.0, 277.0), manner);
        let (stuck, guides) = lines.size(&from, pulled, Grip(1, 1), manner);
        assert_eq!(guides, [Guide::Upright(1920.0)]);
        assert!((stuck.area.w - 960.0).abs() < 1e-6 && (stuck.area.h - 480.0).abs() < 1e-6);
    }
}

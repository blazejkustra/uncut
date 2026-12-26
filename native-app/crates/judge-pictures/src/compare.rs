//! How alike two pictures are, in three numbers that each catch what the others miss.

use std::fmt;

use uncut_media::test_support::{Channel, ssim};
use uncut_render::Picture;

/// Of the grid whose mean colours are compared.
const GRID: (usize, usize) = (48, 27);
/// How far a colour must be from the ground's to count as drawn, of 255.
const DRAWN: u8 = 24;
/// Pixels of the ground around what is drawn that are compared with it.
const MARGIN: usize = 16;

/// Left, top, right and bottom in pixels, the last two not included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area(pub [usize; 4]);

impl Area {
    pub fn whole(size: (u32, u32)) -> Self {
        Self([0, 0, size.0 as usize, size.1 as usize])
    }

    pub fn width(self) -> usize {
        self.0[2] - self.0[0]
    }

    pub fn height(self) -> usize {
        self.0[3] - self.0[1]
    }

    fn union(self, other: Self) -> Self {
        let (a, b) = (self.0, other.0);
        Self([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ])
    }

    fn widened(self, by: usize, size: (u32, u32)) -> Self {
        let [left, top, right, bottom] = self.0;
        Self([
            left.saturating_sub(by),
            top.saturating_sub(by),
            (right + by).min(size.0 as usize),
            (bottom + by).min(size.1 as usize),
        ])
    }

    /// The most that one of the edges differs.
    fn edge_to(self, other: Self) -> usize {
        let edges = self.0.iter().zip(other.0);
        edges.map(|(a, b)| a.abs_diff(b)).max().unwrap_or_default()
    }
}

pub struct Likeness {
    pub similarity: f64,
    /// The largest difference of a region's mean in one of the colours, of 255.
    pub colour: f64,
    /// Of what is drawn on the ground. Infinite when only one of the two draws anything.
    pub edge: f64,
    /// What was compared.
    pub area: Area,
}

impl fmt::Display for Likeness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (similarity, colour, edge) = (self.similarity, self.colour, self.edge);
        write!(f, "{similarity:.4} {colour:>5.2} {edge:>3} px")
    }
}

/// Only what is drawn on the ground counts for the similarity.
pub fn compare(expected: &Picture, actual: &Picture, ground: &Picture) -> Likeness {
    let size = expected.size;
    assert_eq!(size, actual.size);
    let (area, edge) = match (drawn(expected, ground), drawn(actual, ground)) {
        (Some(a), Some(b)) => (a.union(b).widened(MARGIN, size), a.edge_to(b) as f64),
        (None, None) => (Area::whole(size), 0.0),
        _ => (Area::whole(size), f64::INFINITY),
    };
    Likeness {
        similarity: ssim(&grey(expected, area), &grey(actual, area)),
        colour: colour_gap(expected, actual),
        edge,
        area,
    }
}

fn pixels(picture: &Picture) -> &[[u8; 4]] {
    picture.rgba.as_chunks::<4>().0
}

fn drawn(picture: &Picture, ground: &Picture) -> Option<Area> {
    let width = picture.size.0 as usize;
    let pairs = pixels(picture).iter().zip(pixels(ground)).enumerate();
    let differing = pairs.filter(|(_, (a, b))| (0..3).any(|c| a[c].abs_diff(b[c]) > DRAWN));
    let places = differing.map(|(index, _)| {
        let (x, y) = (index % width, index / width);
        Area([x, y, x + 1, y + 1])
    });
    places.reduce(Area::union)
}

fn grey(picture: &Picture, area: Area) -> Channel {
    let width = picture.size.0 as usize;
    let [left, top, right, bottom] = area.0;
    let rows = (top..bottom).map(|y| &pixels(picture)[y * width..][left..right]);
    let luma = |p: &[u8; 4]| {
        0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])
    };
    Channel {
        width: area.width(),
        height: area.height(),
        values: rows.flatten().map(luma).collect(),
    }
}

fn colour_gap(a: &Picture, b: &Picture) -> f64 {
    let (a, b) = (region_means(a), region_means(b));
    let gaps = a.iter().flatten().zip(b.iter().flatten());
    gaps.map(|(a, b)| (a - b).abs()).fold(0.0, f64::max)
}

fn region_means(picture: &Picture) -> Vec<[f64; 3]> {
    let (width, height) = (picture.size.0 as usize, picture.size.1 as usize);
    let mut sums = vec![[0.0; 4]; GRID.0 * GRID.1];
    for (index, pixel) in pixels(picture).iter().enumerate() {
        let (x, y) = (index % width, index / width);
        let sum = &mut sums[y * GRID.1 / height * GRID.0 + x * GRID.0 / width];
        for colour in 0..3 {
            sum[colour] += f64::from(pixel[colour]);
        }
        sum[3] += 1.0;
    }
    sums.iter()
        .map(|[r, g, b, count]| [r / count, g / count, b / count])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (480, 270);

    fn picture(colour: impl Fn(u32, u32) -> u8) -> Picture {
        let places = (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y)));
        let grey = |(x, y)| {
            let value = colour(x, y);
            [value, value, value, 255]
        };
        Picture {
            size: SIZE,
            rgba: places.flat_map(grey).collect(),
        }
    }

    fn block(left: u32, value: u8) -> Picture {
        let inside = move |x, y| (left..left + 60).contains(&x) && (100..120).contains(&y);
        picture(move |x, y| if inside(x, y) { value } else { 20 })
    }

    #[test]
    fn a_picture_is_like_itself() {
        let likeness = compare(&block(100, 200), &block(100, 200), &picture(|_, _| 20));
        assert_eq!((likeness.similarity, likeness.colour), (1.0, 0.0));
        assert_eq!(likeness.edge, 0.0);
        assert_eq!(likeness.area, Area([84, 84, 176, 136]));
    }

    #[test]
    fn a_shift_shows_in_the_box() {
        let likeness = compare(&block(100, 200), &block(103, 200), &picture(|_, _| 20));
        assert_eq!(likeness.edge, 3.0);
        assert!(likeness.similarity < 0.95);
    }

    #[test]
    fn what_is_missing_is_never_within_a_box() {
        let ground = picture(|_, _| 20);
        let likeness = compare(&block(100, 200), &ground, &ground);
        assert_eq!(likeness.edge, f64::INFINITY);
    }

    #[test]
    fn a_shade_shows_in_the_colour() {
        let likeness = compare(
            &picture(|_, _| 100),
            &picture(|_, _| 103),
            &picture(|_, _| 20),
        );
        assert_eq!(likeness.colour, 3.0);
        assert!(likeness.similarity > 0.99);
    }
}

//! Where the content of a frame lies, read from its pixels.

use std::collections::HashMap;

use serde_json::{Value, json};
use uncut_agent::hosts::Region;
use uncut_compat::json::number;
use uncut_compat::number::round;
use uncut_render::Picture;

use super::super::pictures::rgb_of;

type Rgb = [u8; 3];

/// A channel this far from the background is content.
const CONTENT: u8 = 32;
/// A row or a column needs so many pixels of it, so that a speck doesn't move the box.
const LEAST_PIXELS: usize = 2;
const NOTHING: &str = "Nothing in this region differs from its background.";
const BUSY: &str = "The box fills the region, so the offset says nothing: the background is busy. Set a region tight around the element.";

/// In pixels of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

struct Pixels {
    rgb: Vec<u8>,
    width: usize,
}

impl Pixels {
    fn at(&self, x: usize, y: usize) -> Rgb {
        let start = (y * self.width + x) * 3;
        [self.rgb[start], self.rgb[start + 1], self.rgb[start + 2]]
    }

    /// The commonest colour along the edge of an area, alike ones counted as one.
    fn edge_colour(&self, area: Area) -> Rgb {
        let Area {
            x,
            y,
            width,
            height,
        } = area;
        let across = (x..x + width).flat_map(|at| [(at, y), (at, y + height - 1)]);
        let down = (y..y + height).flat_map(|at| [(x, at), (x + width - 1, at)]);
        let mut counts: HashMap<Rgb, (usize, usize, Rgb)> = HashMap::new();
        for (order, (x, y)) in across.chain(down).enumerate() {
            let colour = self.at(x, y);
            let alike = colour.map(|channel| channel >> 4);
            counts.entry(alike).or_insert((0, order, colour)).0 += 1;
        }
        let most = counts
            .into_values()
            .max_by_key(|(count, order, _)| (*count, std::cmp::Reverse(*order)));
        most.map_or([0; 3], |(_, _, colour)| colour)
    }

    /// The box of what isn't like the background.
    fn content(&self, area: Area, background: Rgb) -> Option<Area> {
        let mut columns = vec![0; area.width];
        let mut rows = vec![0; area.height];
        for (down, row) in rows.iter_mut().enumerate() {
            for (across, column) in columns.iter_mut().enumerate() {
                let colour = self.at(area.x + across, area.y + down);
                let mut channels = colour.iter().zip(background);
                if channels.any(|(own, other)| own.abs_diff(other) > CONTENT) {
                    *column += 1;
                    *row += 1;
                }
            }
        }
        let has_content = |count: &usize| *count >= LEAST_PIXELS;
        let left = columns.iter().position(has_content)?;
        let top = rows.iter().position(has_content)?;
        let right = columns.iter().rposition(has_content)?;
        let bottom = rows.iter().rposition(has_content)?;
        Some(Area {
            x: area.x + left,
            y: area.y + top,
            width: right - left + 1,
            height: bottom - top + 1,
        })
    }
}

/// `scale` is how many canvas pixels a pixel of the picture is.
pub fn read(picture: &Picture, region: Region, scale: f64) -> Value {
    let (width, height) = (picture.size.0 as usize, picture.size.1 as usize);
    let place = |at: f64, end: usize| (round(at / scale).max(0.0) as usize).min(end - 1);
    let (x, y) = (place(region.x, width), place(region.y, height));
    let length = |length: f64, room: usize| (round(length / scale) as usize).clamp(1, room);
    let area = Area {
        x,
        y,
        width: length(region.width, width - x),
        height: length(region.height, height - y),
    };
    let pixels = Pixels {
        rgb: rgb_of(picture),
        width,
    };
    let background = pixels.edge_colour(area);
    let [r, g, b] = background;
    let mut found = json!({ "background": format!("#{r:02x}{g:02x}{b:02x}") });
    let Some(content) = pixels.content(area, background) else {
        found["box"] = Value::Null;
        found["note"] = NOTHING.into();
        return found;
    };
    let in_canvas = |length: f64| number(round(length * scale));
    let whole = |length: usize| in_canvas(length as f64);
    found["box"] = json!({
        "x": whole(content.x), "y": whole(content.y),
        "width": whole(content.width), "height": whole(content.height),
    });
    let middle = |start: usize, length: usize| start as f64 + length as f64 / 2.0;
    let across = middle(content.x, content.width) - middle(area.x, area.width);
    let down = middle(content.y, content.height) - middle(area.y, area.height);
    found["offset"] = json!({ "x": in_canvas(across), "y": in_canvas(down) });
    if content.width + 1 >= area.width || content.height + 1 >= area.height {
        found["note"] = BUSY.into();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Region = Region {
        x: 0.0,
        y: 0.0,
        width: 200.0,
        height: 100.0,
    };

    fn with_box(left: u32, top: u32, width: u32, height: u32) -> Picture {
        let is_inside =
            |x, y| (left..left + width).contains(&x) && (top..top + height).contains(&y);
        let level = |x, y| if is_inside(x, y) { 255 } else { 16 };
        let pixels = (0..50).flat_map(|y| (0..100).map(move |x| (x, y)));
        Picture {
            size: (100, 50),
            rgba: pixels
                .flat_map(|(x, y)| [level(x, y), level(x, y), level(x, y), 255])
                .collect(),
        }
    }

    #[test]
    fn a_box_is_found_and_how_far_it_is_off_centre() {
        let found = read(&with_box(20, 10, 40, 20), WHOLE, 2.0);
        let place = json!({ "x": 40, "y": 20, "width": 80, "height": 40 });
        assert_eq!(found["box"], place);
        assert_eq!(found["offset"], json!({ "x": -20, "y": -10 }));
        assert_eq!(found["background"], "#101010");
        assert!(found.get("note").is_none());
    }

    #[test]
    fn an_empty_region_and_a_busy_one_say_so() {
        let empty = Region {
            x: 150.0,
            width: 40.0,
            ..WHOLE
        };
        let picture = with_box(20, 10, 40, 20);
        assert_eq!(read(&picture, empty, 2.0)["note"], NOTHING);
        assert_eq!(read(&with_box(20, 0, 40, 50), WHOLE, 2.0)["note"], BUSY);
    }
}

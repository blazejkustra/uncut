//! The pictures of the tiles: each is made as the timeline would get it, on an empty canvas, and
//! drawn by the renderer that draws the film. What is around it is cut off.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gpui::{AppContext as _, Context, RenderImage, SharedString, Task};
use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};
use uncut_core::Timeline;
use uncut_core::plan::{DefaultLengths, NewComponent, PluginLooks};
use uncut_model::{JsonField as _, Project, Theme};

use super::catalogue::{Adds, Group, Tile};
use crate::host::{Artwork, Grab, Pixels};
use crate::pictures::picture;
use crate::timeline::board::Board;
use crate::timeline::plan::{New, Spot, add_new};

const CANVAS: (u32, u32) = (1920, 1080);
/// A sticker is a third of the canvas, which is plenty for its small tile at half the size.
const STICKER_CANVAS: u32 = CANVAS.1 / 2;
const FPS: f64 = 30.0;
/// How long a sample lasts, so that what moves has come to rest.
const LENGTH: f64 = 300.0;
/// As the tiles.
const GROUND: [u8; 3] = [0x1b; 3];
/// How far a pixel is from the ground when it belongs to the sample.
const FROM_GROUND: u8 = 3;
/// In the pixels of a screen with two to a point.
pub const TILE: (u32, u32) = (288, 162);
pub const STICKER: (u32, u32) = (104, 104);

pub struct Samples {
    artwork: Arc<dyn Artwork>,
    theme: Option<Theme>,
    looks: Arc<PluginLooks>,
    kept: HashMap<SharedString, Option<Arc<RenderImage>>>,
    asked: HashSet<SharedString>,
    waiting: VecDeque<Arc<Tile>>,
    drawing: Option<Task<()>>,
}

impl Samples {
    pub fn new(artwork: Arc<dyn Artwork>) -> Self {
        Self {
            artwork,
            theme: None,
            looks: Arc::default(),
            kept: HashMap::new(),
            asked: HashSet::new(),
            waiting: VecDeque::new(),
            drawing: None,
        }
    }

    pub fn is_waiting(&self) -> bool {
        self.drawing.is_some()
    }

    /// Draws them again when the project's colours and fonts have changed.
    pub fn follow(&mut self, theme: Option<&Theme>, cx: &mut Context<Self>) {
        if self.theme.as_ref() == theme {
            return;
        }
        self.theme = theme.cloned();
        self.start_over(cx);
    }

    pub fn follow_looks(&mut self, looks: Arc<PluginLooks>, cx: &mut Context<Self>) {
        if self.looks != looks {
            self.looks = looks;
            self.start_over(cx);
        }
    }

    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.drawing = None;
        self.waiting.clear();
        self.asked.clear();
        for image in self.kept.drain().filter_map(|(_, image)| image) {
            cx.drop_image(image, None);
        }
    }

    /// The picture, or None until it is drawn.
    pub fn of(&self, tile: &Tile) -> Option<Arc<RenderImage>> {
        self.kept.get(&tile.id).cloned().flatten()
    }

    pub fn ask(&mut self, tile: Arc<Tile>, cx: &mut Context<Self>) {
        if self.asked.insert(tile.id.clone()) {
            self.waiting.push_back(tile);
            self.draw_next(None, cx);
        }
    }

    fn draw_next(&mut self, open: Option<Box<dyn Grab>>, cx: &mut Context<Self>) {
        if self.drawing.is_some() {
            return;
        }
        let Some(tile) = self.waiting.pop_front() else {
            return;
        };
        let (artwork, theme) = (self.artwork.clone(), self.theme.clone());
        let (looks, id) = (self.looks.clone(), tile.id.clone());
        let drawn = cx.background_spawn(async move {
            let mut grab = open.or_else(|| artwork.grab())?;
            let picture = draw(&tile, theme.as_ref(), &looks, &mut *grab);
            Some((grab, picture))
        });
        self.drawing = Some(cx.spawn(async move |this, cx| {
            let drawn = drawn.await;
            this.update(cx, |this, cx| {
                this.drawing = None;
                match drawn {
                    Some((grab, image)) => {
                        this.kept.insert(id, image);
                        this.draw_next(Some(grab), cx);
                    }
                    None => this.waiting.clear(),
                }
                cx.notify();
            })
            .ok();
        }));
    }
}

/// Blocks.
fn draw(
    tile: &Tile,
    theme: Option<&Theme>,
    looks: &PluginLooks,
    grab: &mut dyn Grab,
) -> Option<Arc<RenderImage>> {
    let (timeline, frame) = sample(tile, theme, looks)?;
    let height = match tile.group {
        Group::Stickers => STICKER_CANVAS,
        _ => CANVAS.1,
    };
    let drawn = grab.grab(&Arc::new(timeline), frame, height)?;
    picture(fitted(drawn, tile.group)?)
}

/// A project with nothing but the tile's item.
fn sample(tile: &Tile, theme: Option<&Theme>, looks: &PluginLooks) -> Option<(Timeline, f64)> {
    let Adds::New(new) = &tile.adds else {
        return None;
    };
    let ground = GROUND.map(|level| format!("{level:02x}")).concat();
    let mut project = json!({
        "format": "uncut/0",
        "name": "Sample",
        "canvas": {
            "width": CANVAS.0, "height": CANVAS.1, "fps": FPS,
            "background": format!("#{ground}"),
        },
        "textLooks": 1,
        "media": [],
        "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] }],
    });
    if let Some(theme) = theme {
        project["theme"] = theme.to_value();
    }
    let project = Arc::new(Project::from_value(project).ok()?);
    let board = Board::new(&Timeline::new(&project));
    let (frame, props) = tile.sample();
    let new = match &**new {
        New::Component(new) => {
            let mut new: NewComponent = new.clone();
            new.props.extend(props);
            New::Component(new)
        }
        other => other.clone(),
    };
    let (plan, show) = add_new(
        &board,
        &new,
        looks,
        0.0,
        &Spot::Usual,
        DefaultLengths::default(),
    )
    .ok()?;
    let made = board.desk().draft(&plan.ops).ok()?;
    let mut made = made.to_value();
    for item in items_of(&mut made) {
        item["duration"] = LENGTH.into();
    }
    let made = Arc::new(Project::from_value(made).ok()?);
    Some((Timeline::new(&made), show.unwrap_or(frame)))
}

fn items_of(project: &mut Value) -> impl Iterator<Item = &mut Value> {
    let tracks = project["tracks"].as_array_mut().into_iter().flatten();
    tracks.flat_map(|track| track["items"].as_array_mut().into_iter().flatten())
}

/// What was drawn, in the middle of a tile.
fn fitted(drawn: Pixels, group: Group) -> Option<Pixels> {
    let bytes = Arc::unwrap_or_clone(drawn.bytes);
    let drawn = RgbaImage::from_raw(drawn.width, drawn.height, bytes)?;
    let (left, top, width, height) = extent(&drawn)?;
    let (size, room) = match group {
        Group::Styles => (TILE, (0.84, 0.62)),
        Group::Stickers => (STICKER, (0.84, 0.84)),
        _ => (TILE, (0.86, 0.86)),
    };
    let across = f64::from(size.0) * room.0 / f64::from(width);
    let down = f64::from(size.1) * room.1 / f64::from(height);
    let scale = across.min(down).min(1.0);
    let of = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);
    let cut = imageops::crop_imm(&drawn, left, top, width, height).to_image();
    let small = imageops::resize(&cut, of(width), of(height), FilterType::Triangle);
    let [r, g, b] = GROUND;
    let mut tile = RgbaImage::from_pixel(size.0, size.1, Rgba([r, g, b, 255]));
    let middle = |room: u32, length: u32| i64::from(room.saturating_sub(length) / 2);
    let at = (
        middle(size.0, small.width()),
        middle(size.1, small.height()),
    );
    imageops::overlay(&mut tile, &small, at.0, at.1);
    Some(Pixels {
        width: size.0,
        height: size.1,
        bytes: Arc::new(tile.into_raw()),
    })
}

/// Where the picture isn't the ground: left, top, width and height.
fn extent(picture: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let mut around: Option<(u32, u32, u32, u32)> = None;
    let mut plain: Option<&[u8]> = None;
    for (y, row) in (0..).zip(picture.chunks_exact(picture.width() as usize * 4)) {
        if plain == Some(row) {
            continue;
        }
        let is_drawn = |pixel: &[u8]| {
            let levels = pixel.iter().zip(&GROUND);
            levels
                .into_iter()
                .any(|(level, ground)| level.abs_diff(*ground) > FROM_GROUND)
        };
        let mut pixels = row.chunks_exact(4);
        let Some(first) = pixels.position(is_drawn) else {
            plain = Some(row);
            continue;
        };
        let last = row.chunks_exact(4).rposition(is_drawn).unwrap_or(first);
        let (first, last) = (first as u32, last as u32);
        around = Some(match around {
            None => (first, y, last, y),
            Some((left, top, right, _)) => (first.min(left), top, last.max(right), y),
        });
    }
    let (left, top, right, bottom) = around?;
    Some((left, top, right - left + 1, bottom - top + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_drawing_is_put_in_the_middle_of_its_tile() {
        let [r, g, b] = GROUND;
        let mut drawn = RgbaImage::from_pixel(400, 200, Rgba([r, g, b, 255]));
        for (x, y) in (300..340).flat_map(|x| (20..40).map(move |y| (x, y))) {
            drawn.put_pixel(x, y, Rgba([255; 4]));
        }
        assert_eq!(extent(&drawn), Some((300, 20, 40, 20)));
        let drawn = Pixels {
            width: 400,
            height: 200,
            bytes: Arc::new(drawn.into_raw()),
        };
        let tile = fitted(drawn, Group::Info).unwrap();
        assert_eq!((tile.width, tile.height), TILE);
        let tile = RgbaImage::from_raw(TILE.0, TILE.1, Arc::unwrap_or_clone(tile.bytes)).unwrap();
        assert_eq!(extent(&tile), Some((124, 71, 40, 20)));
    }
}

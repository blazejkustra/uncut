//! The frame in the large picture of the sheet, drawn as the export draws it.

use std::sync::Arc;

use gpui::{AppContext as _, Context, RenderImage, Task};
use uncut_core::Timeline;
use uncut_core::captions::with_languages;
use uncut_engine::shown_in_video;
use uncut_model::Project;

use crate::host::{Artwork, Grab, Pixels};
use crate::pictures::picture;

const NO_BACKGROUND: &str = "#00000000";
/// The two greys behind what is transparent, and the side of their squares in pixels.
const GREYS: [u8; 2] = [0x46, 0x5a];
const SQUARE: usize = 16;

/// What of the project is in the video.
#[derive(Clone, PartialEq)]
pub struct Parts {
    pub has_captions: bool,
    /// Of the captions. None is what the film shows.
    pub language: Option<String>,
    pub is_transparent: bool,
}

#[derive(Clone)]
struct Film {
    project: Arc<Project>,
    parts: Parts,
    timeline: Arc<Timeline>,
}

impl Film {
    fn new(project: &Arc<Project>, parts: Parts) -> Self {
        let mut shown = shown_in_video(project, parts.has_captions);
        if let Some(language) = &parts.language {
            with_languages(&mut shown, std::slice::from_ref(language));
        }
        if parts.is_transparent {
            shown.canvas.background = Some(NO_BACKGROUND.to_string());
        }
        Self {
            project: project.clone(),
            parts,
            timeline: Arc::new(Timeline::new(&Arc::new(shown))),
        }
    }

    fn is_of(&self, project: &Arc<Project>, parts: &Parts) -> bool {
        Arc::ptr_eq(&self.project, project) && self.parts == *parts
    }
}

/// The squares that stand for nothing show wherever the picture is transparent.
fn over_squares(pixels: Pixels) -> Pixels {
    let mut bytes = Arc::unwrap_or_clone(pixels.bytes);
    let rows = bytes.chunks_exact_mut(pixels.width as usize * 4);
    for (y, row) in rows.enumerate() {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let grey = u32::from(GREYS[(x / SQUARE + y / SQUARE) % 2]);
            let [parts @ .., alpha] = pixel;
            let share = u32::from(*alpha);
            for part in parts {
                *part = ((u32::from(*part) * share + grey * (255 - share)) / 255) as u8;
            }
            *alpha = 255;
        }
    }
    Pixels {
        bytes: Arc::new(bytes),
        ..pixels
    }
}

type Drawn = (Box<dyn Grab>, Option<Arc<RenderImage>>);

pub struct Still {
    artwork: Arc<dyn Artwork>,
    height: u32,
    film: Option<Film>,
    frame: f64,
    image: Option<Arc<RenderImage>>,
    /// Kept open, because the next frame is of the same media.
    grab: Option<Box<dyn Grab>>,
    drawing: Option<Task<()>>,
    /// Another frame is wanted than the one that is being drawn.
    is_late: bool,
}

impl Still {
    pub fn new(artwork: Arc<dyn Artwork>, height: u32, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| {
            if let Some(image) = this.image.take() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        Self {
            artwork,
            height,
            film: None,
            frame: 0.0,
            image: None,
            grab: None,
            drawing: None,
            is_late: false,
        }
    }

    /// The frame before stays until the new one is drawn.
    pub fn image(&self) -> Option<Arc<RenderImage>> {
        self.image.clone()
    }

    pub fn show(
        &mut self,
        project: &Arc<Project>,
        parts: Parts,
        frame: f64,
        cx: &mut Context<Self>,
    ) {
        let film = self.film.as_ref();
        let is_same_film = film.is_some_and(|film| film.is_of(project, &parts));
        if is_same_film && self.frame == frame {
            return;
        }
        if !is_same_film {
            self.film = Some(Film::new(project, parts));
        }
        self.frame = frame;
        self.is_late = true;
        self.draw(cx);
    }

    fn draw(&mut self, cx: &mut Context<Self>) {
        if self.drawing.is_some() || !self.is_late {
            return;
        }
        let Some(film) = &self.film else { return };
        self.is_late = false;
        let is_transparent = film.parts.is_transparent;
        let (timeline, frame, height) = (film.timeline.clone(), self.frame, self.height);
        let (artwork, open) = (self.artwork.clone(), self.grab.take());
        let drawn = cx.background_spawn(async move {
            let mut grab = open.or_else(|| artwork.grab())?;
            let image = grab.grab(&timeline, frame, height);
            let image = match is_transparent {
                true => image.map(over_squares),
                false => image,
            };
            let image = image.and_then(picture);
            Some((grab, image))
        });
        self.drawing = Some(cx.spawn(async move |this, cx| {
            let drawn = drawn.await;
            this.update(cx, |this, cx| this.take(drawn, cx)).ok();
        }));
    }

    fn take(&mut self, drawn: Option<Drawn>, cx: &mut Context<Self>) {
        self.drawing = None;
        if let Some((grab, image)) = drawn {
            self.grab = Some(grab);
            if let Some(before) = std::mem::replace(&mut self.image, image) {
                cx.drop_image(before, None);
            }
            cx.notify();
        }
        self.draw(cx);
    }
}

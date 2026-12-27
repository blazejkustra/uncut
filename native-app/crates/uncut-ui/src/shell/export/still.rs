//! The frame in the large picture of the sheet, drawn as the export draws it.

use std::sync::Arc;

use gpui::{AppContext as _, Context, RenderImage, Task};
use uncut_core::Timeline;
use uncut_engine::without_captions;
use uncut_model::Project;

use crate::host::{Artwork, Grab};
use crate::pictures::picture;

/// What of the project is in the video.
#[derive(Clone)]
struct Film {
    project: Arc<Project>,
    has_captions: bool,
    timeline: Arc<Timeline>,
}

impl Film {
    fn new(project: &Arc<Project>, has_captions: bool) -> Self {
        let drawn = match has_captions {
            true => project.clone(),
            false => Arc::new(without_captions(project)),
        };
        Self {
            project: project.clone(),
            has_captions,
            timeline: Arc::new(Timeline::new(&drawn)),
        }
    }

    fn is_of(&self, project: &Arc<Project>, has_captions: bool) -> bool {
        Arc::ptr_eq(&self.project, project) && self.has_captions == has_captions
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
        has_captions: bool,
        frame: f64,
        cx: &mut Context<Self>,
    ) {
        let film = self.film.as_ref();
        let is_same_film = film.is_some_and(|film| film.is_of(project, has_captions));
        if is_same_film && self.frame == frame {
            return;
        }
        if !is_same_film {
            self.film = Some(Film::new(project, has_captions));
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
        let (timeline, frame, height) = (film.timeline.clone(), self.frame, self.height);
        let (artwork, open) = (self.artwork.clone(), self.grab.take());
        let drawn = cx.background_spawn(async move {
            let mut grab = open.or_else(|| artwork.grab())?;
            let image = grab.grab(&timeline, frame, height).and_then(picture);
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

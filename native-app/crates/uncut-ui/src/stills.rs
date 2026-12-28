//! Two frames side by side in the viewer: both sides of a cut, or a clip's first and last frame.

use std::sync::Arc;

use gpui::{
    AnyElement, AppContext as _, Context, ImageSource, InteractiveElement as _, IntoElement as _,
    ObjectFit, ParentElement as _, RenderImage, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, img, px,
};
use uncut_core::Timeline;
use uncut_model::Op;

use crate::host::{Artwork, Grab};
use crate::parts::{Look as _, words};
use crate::pictures::picture;
use crate::theme;
use crate::timeline::board::Board;

const HEIGHT: u32 = 540;

type Images = [Option<Arc<RenderImage>>; 2];

#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub name: SharedString,
    /// Where in its media, or in the project.
    pub time: SharedString,
    /// The frame of the project it shows.
    pub frame: f64,
}

/// Two frames of the project as it is with some edits.
#[derive(Clone)]
pub struct Pair {
    pub board: Arc<Board>,
    pub ops: Vec<Op>,
    pub sides: [Side; 2],
}

impl Pair {
    /// Blocks.
    fn draw(&self, grab: &mut dyn Grab) -> Images {
        let project = match self.ops.is_empty() {
            true => Ok(self.board.project.clone()),
            false => self.board.desk().draft(&self.ops),
        };
        let Ok(project) = project else {
            return [None, None];
        };
        let timeline = Arc::new(Timeline::new(&project));
        let mut draw = |side: &Side| picture(grab.grab(&timeline, side.frame, HEIGHT)?);
        [draw(&self.sides[0]), draw(&self.sides[1])]
    }
}

pub struct Shown {
    pub sides: [Side; 2],
    pub images: Images,
}

pub struct Stills {
    artwork: Arc<dyn Artwork>,
    shown: Option<Shown>,
    next: Option<Pair>,
    /// Kept open while frames show, because the next ones are of the same media.
    grab: Option<Box<dyn Grab>>,
    is_drawing: bool,
}

impl Stills {
    pub fn new(artwork: Arc<dyn Artwork>) -> Self {
        Self {
            artwork,
            shown: None,
            next: None,
            grab: None,
            is_drawing: false,
        }
    }

    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self) -> bool {
        self.is_drawing
    }

    /// The words change at once, the pictures as soon as they are drawn.
    pub fn show(&mut self, pair: Pair, cx: &mut Context<Self>) {
        let images = self.shown.take().map(|shown| shown.images);
        self.shown = Some(Shown {
            sides: pair.sides.clone(),
            images: images.unwrap_or_default(),
        });
        self.next = Some(pair);
        self.draw_next(cx);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.next = None;
        self.grab = None;
        if let Some(shown) = self.shown.take() {
            drop_images(shown.images, cx);
            cx.notify();
        }
    }

    fn draw_next(&mut self, cx: &mut Context<Self>) {
        if self.is_drawing {
            return;
        }
        let Some(pair) = self.next.take() else { return };
        self.is_drawing = true;
        let (artwork, open) = (self.artwork.clone(), self.grab.take());
        let drawn = cx.background_spawn(async move {
            let mut grab = open.or_else(|| artwork.grab())?;
            let images = pair.draw(&mut *grab);
            Some((grab, images))
        });
        cx.spawn(async move |this, cx| {
            let drawn = drawn.await;
            this.update(cx, |this, cx| this.take(drawn, cx)).ok();
        })
        .detach();
    }

    fn take(&mut self, drawn: Option<(Box<dyn Grab>, Images)>, cx: &mut Context<Self>) {
        self.is_drawing = false;
        let Some((grab, images)) = drawn else { return };
        match &mut self.shown {
            Some(shown) => {
                let before = std::mem::replace(&mut shown.images, images);
                drop_images(before, cx);
                self.grab = Some(grab);
                cx.notify();
            }
            None => drop_images(images, cx),
        }
        self.draw_next(cx);
    }
}

fn drop_images(images: Images, cx: &mut Context<Stills>) {
    for image in images.into_iter().flatten() {
        cx.drop_image(image, None);
    }
}

impl Shown {
    /// The two frames beside each other, each with where it is from.
    pub fn pair(&self) -> AnyElement {
        let sides = self.sides.iter().zip(&self.images).enumerate();
        let sides = sides.map(|(index, (side, image))| {
            let picture = image.clone().map(|image| {
                let size = image.size(0);
                let mut place = div().flex().w_full().min_h_0().flex_shrink(1.0);
                place.style().aspect_ratio = Some(size.width.0 as f32 / size.height.0 as f32);
                place.child(
                    img(ImageSource::Render(image))
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
            });
            let told = format!("{}, {}", side.name, side.time);
            div()
                .id(("still", index))
                .role(Role::Image)
                .aria_label(told)
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .justify_center()
                .gap(px(6.0))
                .children(picture)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_center()
                        .gap(px(8.0))
                        .figures()
                        .child(
                            words(side.name.clone(), theme::SMALL, theme::TEXT)
                                .min_w_0()
                                .truncate(),
                        )
                        .child(words(side.time.clone(), theme::SMALL, theme::TEXT_2).flex_none()),
                )
        });
        div()
            .size_full()
            .flex()
            .gap(px(12.0))
            .children(sides)
            .into_any_element()
    }
}

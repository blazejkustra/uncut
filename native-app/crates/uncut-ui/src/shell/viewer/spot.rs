//! What a reviewer marked in the picture, while the playhead stands on their note.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, Context, IntoElement, ParentElement as _, Pixels, Point, Render, Styled as _, Window,
    canvas, div, point, px, size,
};
use uncut_model::ReviewRegion;

use super::pointed::PictureArea;
use crate::desk::Models;
use crate::theme;

pub struct NoteSpot {
    models: Models,
    picture: PictureArea,
    /// Where this view starts in the window.
    origin: Rc<Cell<Point<Pixels>>>,
    shown: Option<ReviewRegion>,
}

impl NoteSpot {
    pub fn new(models: Models, picture: PictureArea, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.desk, |this, _, cx| this.renew(cx))
            .detach();
        cx.observe(&models.transport, |this, _, cx| this.renew(cx))
            .detach();
        cx.observe(&models.session, |this, _, cx| this.renew(cx))
            .detach();
        Self {
            models,
            picture,
            origin: Rc::default(),
            shown: None,
        }
    }

    fn region(&self, cx: &Context<Self>) -> Option<ReviewRegion> {
        let id = self.models.desk.read(cx).note.as_ref()?;
        let board = self.models.session.read(cx).kept_board()?;
        let mut notes = board.project.review_notes.iter().flatten();
        let note = notes.find(|note| note.id == *id)?;
        let transport = self.models.transport.read(cx);
        let is_there = !transport.is_playing() && (transport.frame() - note.frame).abs() < 1.0;
        note.region.clone().filter(|_| is_there)
    }

    fn renew(&mut self, cx: &mut Context<Self>) {
        let region = self.region(cx);
        if region != self.shown {
            self.shown = region;
            cx.notify();
        }
    }

    fn bounds(&self) -> Option<Bounds<Pixels>> {
        let (region, shown) = (self.shown.as_ref()?, self.picture.get()?);
        let corner = point(
            px((shown.x + region.x * shown.w) as f32),
            px((shown.y + region.y * shown.h) as f32),
        );
        let size = size(
            px((region.w * shown.w) as f32),
            px((region.h * shown.h) as f32),
        );
        Some(Bounds::new(corner - self.origin.get(), size))
    }
}

impl Render for NoteSpot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let origin = self.origin.clone();
        let measure = canvas(
            move |bounds, _, _| origin.set(bounds.origin),
            |_, (), _, _| (),
        );
        let spot = self.bounds().map(|bounds| {
            div()
                .absolute()
                .left(bounds.origin.x)
                .top(bounds.origin.y)
                .w(bounds.size.width)
                .h(bounds.size.height)
                .rounded(theme::RADIUS_CLIP)
                .border_2()
                .border_color(theme::WARNING)
        });
        div()
            .absolute()
            .inset_0()
            .child(measure.absolute().inset_0().size_full())
            .children(spot)
    }
}

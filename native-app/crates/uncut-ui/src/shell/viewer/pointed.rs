//! The menu of what lies under the pointer in the picture.

use gpui::{App, Pixels, Point, Window};
use uncut_engine::Places;
use uncut_model::Id;

pub use super::framing::PictureArea;
use crate::desk::Models;
use crate::menus::{On, picture_menu};
use crate::parts::Popups;
use crate::preferences::new_lengths;
use crate::session::Pick;
use crate::shell::titles::place;
use crate::timeline::applied::{Applied, has_picture};
use crate::timeline::board::Clip;
use crate::timeline::incoming::{InPicture, NewDrag};
use crate::timeline::plan::{Plan, Planned, Spot, add_new};

/// Seconds. What takes longer to build up shows as far as it has come by then.
const SHOWS_WITHIN: f64 = 1.5;

pub struct Pointed {
    picture: PictureArea,
    /// The picture shows what a drag over it would do.
    is_carrying: bool,
    /// Made at the first menu, since it reads the fonts.
    places: Option<Places>,
}

impl Pointed {
    pub fn new(picture: PictureArea) -> Self {
        Self {
            picture,
            is_carrying: false,
            places: None,
        }
    }

    /// Where a point of the window lies on the canvas.
    fn on_canvas(&self, at: Point<Pixels>, models: &Models, cx: &App) -> Option<(f64, f64)> {
        let timeline = models.transport.read(cx).timeline()?;
        let area = self.picture.get().filter(|area| area.w > 0.0)?;
        let scale = timeline.project().canvas.width / area.w;
        let across = (f64::from(at.x) - area.x) * scale;
        Some((across, (f64::from(at.y) - area.y) * scale))
    }

    /// The same, on the nearest edge for a point beside the picture.
    fn landing(&self, at: Point<Pixels>, models: &Models, cx: &App) -> Option<Spot> {
        let (x, y) = self.on_canvas(at, models, cx)?;
        let board = models.session.read(cx).kept_board()?;
        let canvas = &board.project.canvas;
        let x = x.clamp(0.0, canvas.width);
        Some(Spot::Canvas(x, y.clamp(0.0, canvas.height)))
    }

    /// Shows a title as it would be if it were let go here.
    pub fn carry_new(&mut self, drag: &NewDrag, at: Point<Pixels>, models: &Models, cx: &mut App) {
        let landing = self.landing(at, models, cx);
        let Some((spot, board)) = landing.zip(models.session.read(cx).kept_board()) else {
            return self.leave(models, cx);
        };
        let playhead = models.transport.read(cx).frame();
        let added = add_new(
            &board,
            &drag.new,
            &drag.looks,
            playhead,
            &spot,
            new_lengths(cx),
        );
        let Ok((plan, show)) = added else {
            return self.leave(models, cx);
        };
        let moved_in = playhead + (drag.shows_after.min(SHOWS_WITHIN) * board.fps).round();
        self.show(&plan, Some(show.unwrap_or(moved_in)), models, cx);
    }

    pub fn carry_effect(
        &mut self,
        applied: &Applied,
        at: Point<Pixels>,
        models: &Models,
        cx: &mut App,
    ) {
        match self.applied(applied, at, models, cx) {
            Some(Ok(plan)) => self.show(&plan, None, models, cx),
            _ => self.leave(models, cx),
        }
    }

    fn applied(
        &mut self,
        applied: &Applied,
        at: Point<Pixels>,
        models: &Models,
        cx: &App,
    ) -> Option<Planned> {
        let under = self.topmost(at, models, cx, has_picture);
        let board = models.session.read(cx).kept_board()?;
        Some(applied.drop_on_picture(&board, under.as_ref()))
    }

    fn show(&mut self, plan: &Plan, frame: Option<f64>, models: &Models, cx: &mut App) {
        self.is_carrying = true;
        cx.set_global(InPicture(true));
        models
            .session
            .update(cx, |session, cx| session.preview(Some(plan), cx));
        models.transport.update(cx, |transport, cx| {
            transport.close_source(cx);
            if !transport.is_playing() {
                transport.skim(frame, cx);
            }
        });
    }

    /// The drag went elsewhere or was given up.
    pub fn leave(&mut self, models: &Models, cx: &mut App) {
        if std::mem::take(&mut self.is_carrying) {
            cx.set_global(InPicture(false));
            models
                .transport
                .update(cx, |transport, cx| transport.skim(None, cx));
            models
                .session
                .update(cx, |session, cx| session.preview(None, cx));
        }
    }

    /// Puts a title where it was let go.
    pub fn take(&mut self, drag: &NewDrag, models: &Models, window: &mut Window, cx: &mut App) {
        self.leave(models, cx);
        if let Some(at) = self.landing(window.mouse_position(), models, cx) {
            place(models, &drag.new, &drag.looks, &at, window, cx);
        }
    }

    pub fn take_effect(
        &mut self,
        applied: &Applied,
        models: &Models,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.leave(models, cx);
        if let Some(planned) = self.applied(applied, window.mouse_position(), models, cx) {
            let session = models.session.clone();
            session.update(cx, |session, cx| session.edit(planned, window, cx));
        }
    }

    fn topmost(
        &mut self,
        at: Point<Pixels>,
        models: &Models,
        cx: &App,
        fits: impl Fn(&Clip) -> bool,
    ) -> Option<Id> {
        let transport = models.transport.read(cx);
        let timeline = transport.timeline()?;
        let (x, y) = self.on_canvas(at, models, cx)?;
        let places = self.places.get_or_insert_default();
        let frame = transport.frame().floor();
        let board = models.session.read(cx).kept_board()?;
        let items = places.items_at(timeline, frame, (x, y));
        items
            .into_iter()
            .find(|id| board.clip(id).is_some_and(&fits))
    }

    pub fn open_menu(
        &mut self,
        at: Point<Pixels>,
        models: &Models,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(id) = self.topmost(at, models, cx, |_| true) else {
            return;
        };
        models.session.update(cx, |session, cx| {
            session.select(&id, Pick::Only, false, cx);
        });
        let on = On::here(models, cx).at(at).item(&id);
        let entries = picture_menu(on, models, cx);
        Popups::menu_of("Picture", at, entries, window, cx);
    }
}

//! The menu of what lies under the pointer in the picture.

use gpui::{App, Pixels, Point, Window};
use uncut_engine::Places;

pub use super::framing::PictureArea;
use crate::desk::Models;
use crate::menus::{On, picture_menu};
use crate::parts::Popups;
use crate::session::Pick;
use crate::shell::titles::place;
use crate::timeline::incoming::NewDrag;
use crate::timeline::plan::Spot;

pub struct Pointed {
    picture: PictureArea,
    /// Made at the first menu, since it reads the fonts.
    places: Option<Places>,
}

impl Pointed {
    pub fn new(picture: PictureArea) -> Self {
        Self {
            picture,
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

    /// Puts a title where it was let go.
    pub fn take(&self, drag: &NewDrag, models: &Models, window: &mut Window, cx: &mut App) {
        if let Some((x, y)) = self.on_canvas(window.mouse_position(), models, cx) {
            let at = Spot::Canvas(x, y);
            place(models, &drag.new, &drag.looks, &at, window, cx);
        }
    }

    fn item(&mut self, at: Point<Pixels>, models: &Models, cx: &App) -> Option<String> {
        let transport = models.transport.read(cx);
        let timeline = transport.timeline()?;
        let (x, y) = self.on_canvas(at, models, cx)?;
        let places = self.places.get_or_insert_default();
        let frame = transport.frame().floor();
        let board = models.session.read(cx).kept_board()?;
        let items = places.items_at(timeline, frame, (x, y));
        items.into_iter().find(|id| board.clip(id).is_some())
    }

    pub fn open_menu(
        &mut self,
        at: Point<Pixels>,
        models: &Models,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(id) = self.item(at, models, cx) else {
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

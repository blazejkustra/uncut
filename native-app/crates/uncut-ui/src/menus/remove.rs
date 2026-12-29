//! Taking media out of the project. It asks first when items go with it.

use gpui::{App, AppContext as _, Context, IntoElement, Render, SharedString, Window};
use uncut_model::Id;

use crate::desk::Models;
use crate::parts::{Button, Popups, sheet, words};
use crate::theme;
use crate::timeline::plan::remove_media;

struct Removal {
    models: Models,
    media: Id,
    name: SharedString,
    uses: usize,
}

pub fn ask(models: &Models, media: &Id, window: &mut Window, cx: &mut App) {
    let Some(board) = models.session.read(cx).kept_board() else {
        return;
    };
    let mut all = board.project.media.iter();
    let name = all.find(|it| it.id == *media).map(|it| it.name.clone());
    match board.desk().remove_media(media) {
        Ok(removal) if removal.items > 0 => {
            let view = cx.new(|_| Removal {
                models: models.clone(),
                media: media.clone(),
                name: name.unwrap_or_default().into(),
                uses: removal.items,
            });
            Popups::open_sheet(view.into(), window, cx);
        }
        _ => remove(models, media, window, cx),
    }
}

fn remove(models: &Models, media: &Id, window: &mut Window, cx: &mut App) {
    models.session.update(cx, |session, cx| {
        if let Some(board) = session.kept_board() {
            session.edit(remove_media(&board, media), window, cx);
        }
    });
}

impl Render for Removal {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let items = match self.uses {
            1 => "1 item on the timeline goes".to_string(),
            uses => format!("{uses} items on the timeline go"),
        };
        let text = format!("{items} with it. The file stays on the disk.");
        let text = words(text, theme::BODY, theme::TEXT_2);
        let keep = Button::secondary("keep", "Cancel")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        let (models, media) = (self.models.clone(), self.media.clone());
        let go = Button::primary("remove", "Remove").on_press(move |_, window, cx| {
            Popups::close_sheet(window, cx);
            remove(&models, &media, window, cx);
        });
        let title = format!("Remove {} from the project?", self.name);
        let buttons = vec![keep.into_any_element(), go.into_any_element()];
        sheet(title, 420.0, text, buttons)
    }
}

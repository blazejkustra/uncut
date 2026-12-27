//! A flow of a device recorded again, in the place of the take that is there.

use gpui::{App, Window};
use uncut_model::Media;
use uncut_protocol::{CaptureAgain, ShootAgain, call};

use crate::desk::Models;
use crate::parts::{Popups, Toast};

pub(crate) fn shoot_again(media: &Media, models: &Models, window: &mut Window, cx: &mut App) {
    let client = models.session.read(cx).client.clone();
    let asked = ShootAgain {
        media_id: media.id.clone(),
    };
    let shooting = call::<CaptureAgain>(&client, asked);
    let text = format!("Recording {} again. Leave the device alone", media.name);
    let shown = Popups::toast(Toast::new(text).stays(), window, cx);
    window
        .spawn(cx, async move |cx| {
            let shot = shooting.await;
            cx.update(|window, cx| {
                Popups::withdraw_toast(shown, window, cx);
                let toast = match shot {
                    Ok(shot) => {
                        let done = format!("{} shows the new take.", shot.name);
                        let lines = std::iter::once(done).chain(shot.warnings);
                        Toast::new(lines.collect::<Vec<_>>().join(" "))
                    }
                    Err(refusal) => Toast::error(refusal.message),
                };
                Popups::toast(toast, window, cx);
            })
            .ok();
        })
        .detach();
}

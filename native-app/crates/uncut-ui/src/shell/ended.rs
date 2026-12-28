//! What can be done about a graphic that only older versions of Uncut drew.

use gpui::{App, Window};
use uncut_core::ended::EndedGraphic;

use super::chat::item_chip;
use crate::desk::Models;
use crate::kits::ToChat;
use crate::number::clock;
use crate::session::{Pick, Session};
use crate::timeline::plan;

/// Selects it with the playhead on its first frame.
pub fn show(graphic: &EndedGraphic, models: &Models, cx: &mut App) {
    models
        .transport
        .update(cx, |transport, cx| transport.seek(graphic.from, cx));
    models.session.update(cx, |session, cx| {
        session.select(&graphic.item, Pick::Only, false, cx);
    });
}

pub fn remove(id: &str, models: &Models, window: &mut Window, cx: &mut App) {
    models.session.update(cx, |session: &mut Session, cx| {
        if let Some(board) = session.kept_board() {
            session.edit(
                plan::delete(&board, &[id.to_string()], plan::Reach::Linked),
                window,
                cx,
            );
        }
    });
}

/// Writes the message to the agent, which the user sends.
pub fn ask_to_remake(id: &str, models: &Models, cx: &mut App) {
    let Some(board) = models.session.read(cx).kept_board() else {
        return;
    };
    let Some(clip) = board.clip(id) else {
        return;
    };
    let source = clip.item.src.as_deref().unwrap_or_default();
    let file = source.rsplit('/').next().unwrap_or_default();
    let (from, to) = (clock(clip.start / board.fps), clock(clip.end() / board.fps));
    let text = format!(
        "Make the graphic at {from} to {to} again. Its file {file} is from an older version of \
         Uncut, which nothing draws any more. Keep its words, its place and its times."
    );
    let chips = vec![item_chip(clip, board.fps)];
    models
        .kits
        .update(cx, |_, cx| cx.emit(ToChat { text, chips }));
}

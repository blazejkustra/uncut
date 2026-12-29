use gpui::{App, ClipboardItem, MouseDownEvent, Window};
use gpui_kit::base::TextSelection;

use super::Act;
use crate::commands::act;
use crate::desk::Models;
use crate::parts::{Item, Popups};

/// For text that can be selected but not changed. Fields bring a menu of their own.
pub fn open_text_menu(event: &MouseDownEvent, window: &mut Window, cx: &mut App) {
    let text = TextSelection::selected_text(window, cx);
    if text.trim().is_empty() {
        return;
    }
    let copy = Item::new("Copy", move |_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    });
    let entries = vec![copy.key("⌘C").into()];
    Popups::menu_of("Text", event.position, entries, window, cx);
}

/// ⌘C: the text that is selected, else the selected clips.
pub fn copy_text_or_clips(models: &Models, window: &mut Window, cx: &mut App) {
    match TextSelection::selected_text(window, cx).is_empty() {
        true => act(Act::Copy, models, window, cx),
        false => cx.propagate(),
    }
}

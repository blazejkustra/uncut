//! The keys of the editor, as this Mac's settings have them.

use gpui::{App, Keystroke, Window};
use uncut_keymap::Press;
pub use uncut_keymap::{Check, Choice, Command, FIXED, Fixed, Group, Preset, Settle};

use crate::preferences::preferences;

/// The command a key runs.
pub fn command_of(key: &str, cx: &App) -> Option<Command> {
    preferences(cx).keymap.command(key)
}

/// The first key of a command, for tooltips and menus.
pub fn key_for(command: Command, cx: &App) -> String {
    let keys = preferences(cx).keymap.keys(command);
    keys.into_iter().next().unwrap_or_default()
}

/// The key of an event, as the keymap writes it. GPUI leaves ⇧ out of a stroke when it changed
/// the character, so the window is asked for it.
pub fn key_of(stroke: &Keystroke, code: Option<u16>, window: &Window) -> String {
    let held = stroke.modifiers;
    let press = Press {
        key: &stroke.key,
        code,
        control: held.control,
        option: held.alt,
        shift: held.shift || window.modifiers().shift,
        command: held.platform,
    };
    press.written()
}

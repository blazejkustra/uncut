//! The keys of the editor. A key is written the way it is shown: modifiers in the order of
//! macOS, then the key: "⇧⌘K", "S", "Space", "−". The menu's own keys are in `menus`.

mod choice;
mod presets;

use gpui::{App, Keystroke};

pub use choice::{Check, Choice, Settle};
pub use presets::{FIXED, Fixed, Preset, reserved};

use crate::preferences::preferences;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Playback,
    Edit,
    Timeline,
    View,
    App,
}

impl Group {
    pub const ALL: [Self; 5] = [
        Self::Playback,
        Self::Edit,
        Self::Timeline,
        Self::View,
        Self::App,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Playback => "Playback",
            Self::Edit => "Edit",
            Self::Timeline => "Timeline",
            Self::View => "View",
            Self::App => "App",
        }
    }
}

macro_rules! commands {
    ($($group:ident { $($command:ident: $does:expr, $keys:expr;)* })*) => {
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash,
            serde::Serialize, serde::Deserialize,
        )]
        #[serde(rename_all = "camelCase")]
        pub enum Command {
            $($($command,)*)*
        }

        impl Command {
            pub const ALL: &'static [Self] = &[$($(Self::$command,)*)*];

            /// Uncut's own keys.
            fn default_keys(self) -> &'static [&'static str] {
                match self {
                    $($(Self::$command => &$keys,)*)*
                }
            }

            pub fn does(self) -> &'static str {
                match self {
                    $($(Self::$command => $does,)*)*
                }
            }

            pub fn group(self) -> Group {
                match self {
                    $($(Self::$command => Group::$group,)*)*
                }
            }
        }
    };
}

commands! {
    Playback {
        Play: "Play or pause", ["Space"];
        ShuttleBack: "Play backwards, again to go faster", ["J"];
        Pause: "Pause", ["K"];
        ShuttleForward: "Play forwards, again to go faster", ["L"];
        FrameBack: "One frame back", ["←"];
        FrameForward: "One frame forward", ["→"];
        SecondBack: "One second back", ["⇧←"];
        SecondForward: "One second forward", ["⇧→"];
        ToStart: "Go to the start", ["Home"];
        ToEnd: "Go to the end", ["End"];
        PreviousEdit: "Previous edit", ["↑"];
        NextEdit: "Next edit", ["↓"];
        PreviousKey: "Previous keyframe", ["["];
        NextKey: "Next keyframe", ["]"];
        MarkIn: "Mark in at the playhead", ["I"];
        MarkOut: "Mark out at the playhead", ["O"];
    }
    Edit {
        Split: "Split at the playhead", ["S", "⌘B"];
        SplitAll: "Split all tracks at the playhead", ["⇧⌘K"];
        Delete: "Delete and leave a gap", ["⌫", "Delete"];
        RippleDelete: "Delete and close the gap", ["⇧⌫", "⇧Delete"];
        Duplicate: "Duplicate the selection", ["⌘D"];
        Deselect: "Deselect", ["Esc"];
    }
    Timeline {
        ZoomIn: "Zoom in", ["+", "⌘=", "="];
        ZoomOut: "Zoom out", ["−", "⌘−"];
        Fit: "Fit the project", ["⌘0"];
        ToolSelect: "Select tool, held for a moment's use", ["V"];
        ToolBlade: "Blade tool, held for a moment's use", ["C"];
        ToolSlip: "Slip tool, held for a moment's use", ["Y"];
        ToolRoll: "Roll tool, held for a moment's use", ["N"];
        ToolHand: "Hand tool, held for a moment's use", ["H"];
    }
    App {
        Shortcuts: "Keyboard shortcuts", ["?"];
    }
}

/// The command a key runs.
pub fn command_of(key: &str, cx: &App) -> Option<Command> {
    preferences(cx).keymap.command(key)
}

/// The first key of a command, for tooltips and menus.
pub fn key_for(command: Command, cx: &App) -> String {
    let keys = preferences(cx).keymap.keys(command);
    keys.into_iter().next().unwrap_or_default()
}

/// The key of an event, as the keymap writes it. With ⌥ or ⌃ held the character says nothing
/// about the key, so the physical key counts.
pub fn key_of(stroke: &Keystroke, code: Option<u16>) -> String {
    let modifiers = stroke.modifiers;
    let physical = code
        .filter(|_| modifiers.alt || modifiers.control)
        .and_then(printed);
    let key = named(&stroke.key)
        .or(physical)
        .map(str::to_string)
        .unwrap_or_else(|| match stroke.key.as_str() {
            "-" => "−".to_string(),
            key => key.to_uppercase(),
        });
    let mark = |held: bool, mark: &'static str| if held { mark } else { "" };
    format!(
        "{}{}{}{}{key}",
        mark(modifiers.control, "⌃"),
        mark(modifiers.alt, "⌥"),
        mark(modifiers.shift, "⇧"),
        mark(modifiers.platform, "⌘"),
    )
}

fn named(key: &str) -> Option<&'static str> {
    let name = match key {
        "space" => "Space",
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        "home" => "Home",
        "end" => "End",
        "backspace" => "⌫",
        "delete" => "Delete",
        "escape" => "Esc",
        "enter" => "↩",
        "tab" => "⇥",
        "pageup" => "Page Up",
        "pagedown" => "Page Down",
        _ => return None,
    };
    Some(name)
}

/// What a US keyboard prints on the key macOS numbers so.
fn printed(code: u16) -> Option<&'static str> {
    const LETTERS: [&str; 51] = [
        "A", "S", "D", "F", "H", "G", "Z", "X", "C", "V", "", "B", "Q", "W", "E", "R", "Y", "T",
        "1", "2", "3", "4", "6", "5", "=", "9", "7", "−", "8", "0", "]", "O", "U", "[", "I", "P",
        "", "L", "J", "'", "K", ";", "\\", ",", "/", "N", "M", ".", "", "", "`",
    ];
    let key = LETTERS.get(usize::from(code)).copied()?;
    (!key.is_empty()).then_some(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Modifiers;

    fn stroke(key: &str, modifiers: Modifiers) -> Keystroke {
        Keystroke {
            modifiers,
            key: key.to_string(),
            key_char: None,
        }
    }

    #[test]
    fn keys_are_written_as_they_are_shown() {
        let command = Modifiers::command();
        assert_eq!(key_of(&stroke("s", Modifiers::none()), None), "S");
        assert_eq!(key_of(&stroke("space", Modifiers::none()), None), "Space");
        assert_eq!(key_of(&stroke("-", command), None), "⌘−");
        assert_eq!(
            key_of(&stroke("k", Modifiers::command_shift()), None),
            "⇧⌘K"
        );
        assert_eq!(key_of(&stroke("left", Modifiers::shift()), None), "⇧←");
        assert_eq!(key_of(&stroke("+", Modifiers::none()), None), "+");
    }

    #[test]
    fn with_option_the_physical_key_counts() {
        let option = Modifiers::alt();
        assert_eq!(key_of(&stroke("ł", option), Some(37)), "⌥L");
        assert_eq!(key_of(&stroke("…", option), Some(41)), "⌥;");
        assert_eq!(key_of(&stroke("backspace", option), Some(51)), "⌥⌫");
        assert_eq!(key_of(&stroke("q", Modifiers::none()), Some(0)), "Q");
    }
}

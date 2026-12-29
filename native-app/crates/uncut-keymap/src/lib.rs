//! The commands that keys run, the keys of other editors, and what a person changed. A key is
//! written the way it is shown: modifiers in the order of macOS, then the key: "⇧⌘K", "S",
//! "Space", "−". The menu's own keys can't be taken.

mod choice;
mod presets;

pub use choice::{Check, Choice, Settle};
pub use presets::{FIXED, Fixed, Preset, reserved};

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
            pub fn default_keys(self) -> &'static [&'static str] {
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
        SplitAll: "Split all tracks", ["⇧⌘K"];
        Delete: "Delete", ["⌫", "Delete"];
        RippleDelete: "Delete and close the gap", ["⇧⌫", "⇧Delete"];
        Duplicate: "Duplicate", ["⌘D"];
        ZoomToPart: "Zoom to a part of the picture", ["Z"];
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
        AddToChat: "Add to chat", ["⌘L"];
        Shortcuts: "Keyboard shortcuts", ["?"];
    }
}

/// A key as macOS and GPUI tell it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Press<'a> {
    /// A name such as "left", or what the key prints: with ⇧ held, what it prints then.
    pub key: &'a str,
    /// The number macOS has for the place of the key.
    pub code: Option<u16>,
    pub control: bool,
    pub option: bool,
    pub shift: bool,
    pub command: bool,
}

impl Press<'_> {
    /// With ⌥ or ⌃ held the character says nothing about the key, so its place counts. A ⇧ that
    /// already made the character isn't shown again.
    pub fn written(&self) -> String {
        let place = self.code.and_then(printed);
        let is_letter = self.key.to_uppercase() != self.key.to_lowercase();
        let (key, shows_shift) = if let Some(name) = named(self.key) {
            (name.to_string(), true)
        } else if let Some(place) = place.filter(|_| self.option || self.control) {
            (place.to_string(), true)
        } else if is_letter {
            (self.key.to_uppercase(), true)
        } else {
            let place = place.filter(|_| self.command && self.shift);
            let key = place.unwrap_or(if self.key == "-" { "−" } else { self.key });
            (key.to_string(), self.command)
        };
        let mark = |held: bool, mark: &'static str| if held { mark } else { "" };
        format!(
            "{}{}{}{}{key}",
            mark(self.control, "⌃"),
            mark(self.option, "⌥"),
            mark(self.shift && shows_shift, "⇧"),
            mark(self.command, "⌘"),
        )
    }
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

    fn written(key: &str, code: u16, held: &str) -> String {
        let press = Press {
            key,
            code: Some(code),
            control: held.contains('⌃'),
            option: held.contains('⌥'),
            shift: held.contains('⇧'),
            command: held.contains('⌘'),
        };
        press.written()
    }

    #[test]
    fn a_key_is_written_as_it_is_shown_whatever_the_layout_prints() {
        for (key, code, held, shown) in [
            ("s", 1, "", "S"),
            ("space", 49, "", "Space"),
            ("-", 27, "⌘", "⌘−"),
            ("k", 40, "⇧⌘", "⇧⌘K"),
            ("left", 123, "⇧", "⇧←"),
            ("backspace", 51, "⌥", "⌥⌫"),
            ("+", 24, "⇧", "+"),
            ("Ö", 41, "⇧", "⇧Ö"),
            ("q", 0, "", "Q"),
            ("ł", 37, "⌥", "⌥L"),
            ("!", 18, "⌥⇧", "⌥⇧1"),
            ("{", 33, "⇧⌘", "⇧⌘["),
        ] {
            assert_eq!(written(key, code, held), shown);
        }
    }
}

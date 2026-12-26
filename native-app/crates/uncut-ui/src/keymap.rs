//! The keys of the editor. A key is written the way it is shown: modifiers in the order of
//! macOS, then the key: "⇧⌘K", "S", "Space", "−". The menu's own keys are in `menus`.

use gpui::{App, Global, Keystroke};

macro_rules! commands {
    ($($command:ident: $keys:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Command {
            $($command,)*
        }

        impl Command {
            pub const ALL: &'static [Self] = &[$(Self::$command,)*];

            /// Uncut's own keys.
            fn default_keys(self) -> &'static [&'static str] {
                match self {
                    $(Self::$command => &$keys,)*
                }
            }
        }
    };
}

commands! {
    Play: ["Space"];
    ShuttleBack: ["J"];
    Pause: ["K"];
    ShuttleForward: ["L"];
    FrameBack: ["←"];
    FrameForward: ["→"];
    SecondBack: ["⇧←"];
    SecondForward: ["⇧→"];
    ToStart: ["Home"];
    ToEnd: ["End"];
    PreviousEdit: ["↑"];
    NextEdit: ["↓"];
    PreviousKey: ["["];
    NextKey: ["]"];
    MarkIn: ["I"];
    MarkOut: ["O"];
    Split: ["S", "⌘B"];
    SplitAll: ["⇧⌘K"];
    Delete: ["⌫", "Delete"];
    RippleDelete: ["⇧⌫", "⇧Delete"];
    Duplicate: ["⌘D"];
    Deselect: ["Esc"];
    ZoomIn: ["+", "⌘=", "="];
    ZoomOut: ["−", "⌘−"];
    Fit: ["⌘0"];
    ToolSelect: ["V"];
    ToolBlade: ["C"];
    ToolHand: ["H"];
}

#[derive(Clone, Debug)]
pub struct Keymap {
    keys: Vec<(Command, Vec<String>)>,
}

impl Default for Keymap {
    fn default() -> Self {
        let keys = |command: &Command| {
            let keys = command.default_keys().iter();
            (*command, keys.map(|key| key.to_string()).collect())
        };
        Self {
            keys: Command::ALL.iter().map(keys).collect(),
        }
    }
}

impl Global for Keymap {}

/// The keys of all windows.
pub fn keymap(cx: &App) -> &Keymap {
    cx.global::<Keymap>()
}

impl Keymap {
    pub fn command(&self, key: &str) -> Option<Command> {
        let mut keys = self.keys.iter();
        keys.find(|(_, keys)| keys.iter().any(|it| it == key))
            .map(|(command, _)| *command)
    }

    /// The first key of a command, for tooltips.
    pub fn key(&self, command: Command) -> &str {
        let keys = self.keys.iter().find(|(it, _)| *it == command);
        keys.and_then(|(_, keys)| keys.first())
            .map_or("", String::as_str)
    }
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

    /// Keys of the menu and of macOS, which no command can take.
    const RESERVED: [&str; 24] = [
        "⌘A", "⌘C", "⌘X", "⌘V", "⌘Z", "⇧⌘Z", "⇧⌘L", "⇧⌘I", "⇧⌘T", "⇧⌘F", "⌥⌘L", "⌥⌘1", "⌥⌘2",
        "⌥⌘3", "⌘E", "⌘,", "⌘W", "⌘N", "⌘O", "⌘Q", "⌘H", "⌥⌘H", "⌘M", "⌃⌘F",
    ];

    #[test]
    fn every_key_runs_one_command_and_none_of_the_menus() {
        let keymap = Keymap::default();
        let mut keys: Vec<&String> = keymap.keys.iter().flat_map(|(_, keys)| keys).collect();
        let count = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), count);
        assert!(keys.iter().all(|key| !RESERVED.contains(&key.as_str())));
    }

    #[test]
    fn a_command_has_a_first_key_to_show_and_more_that_work() {
        let keymap = Keymap::default();
        assert_eq!(keymap.command("⌘B"), Some(Command::Split));
        assert_eq!(keymap.command("Space"), Some(Command::Play));
        assert_eq!(keymap.key(Command::ZoomOut), "−");
    }
}

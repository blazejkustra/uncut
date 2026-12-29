//! The keys of other editors, and the keys nobody can take.

use serde::{Deserialize, Serialize};

use super::{Command, Group};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Preset {
    #[default]
    Uncut,
    Premiere,
    Resolve,
    FinalCut,
}

type Keys = &'static [&'static str];

impl Preset {
    pub const ALL: [Self; 4] = [Self::Uncut, Self::Premiere, Self::Resolve, Self::FinalCut];

    pub fn name(self) -> &'static str {
        match self {
            Self::Uncut => "Uncut",
            Self::Premiere => "Premiere Pro",
            Self::Resolve => "DaVinci Resolve",
            Self::FinalCut => "Final Cut Pro",
        }
    }

    /// The keys that differ from Uncut's.
    fn own(self) -> &'static [(Command, Keys)] {
        use Command::*;
        match self {
            Self::Uncut => &[],
            Self::Premiere => &[
                (Split, &["⌘K"]),
                (Delete, &["⌫", "Delete"]),
                (RippleDelete, &["⇧Delete", "⌥⌫"]),
                (ZoomIn, &["="]),
                (ZoomOut, &["−"]),
                (Fit, &["\\"]),
                (Deselect, &["⇧⌘A"]),
                (ToolSelect, &["V"]),
                (ToolBlade, &["C"]),
                (ToolSlip, &["Y"]),
                (ToolRoll, &["N"]),
                (ToolHand, &["H"]),
            ],
            Self::Resolve => &[
                (Split, &["⌘B", "⌘\\"]),
                (Delete, &["⌫", "Delete"]),
                (RippleDelete, &["⇧⌫"]),
                (ToolSelect, &["A"]),
                (ToolBlade, &["B"]),
                (ToolSlip, &["T"]),
                (ToolRoll, &["⇧T"]),
                (ZoomIn, &["⌘="]),
                (ZoomOut, &["⌘−"]),
                (Fit, &["⇧Z"]),
                (PreviousKey, &["["]),
                (NextKey, &["]"]),
                (Deselect, &["⇧⌘A"]),
            ],
            Self::FinalCut => &[
                (Split, &["⌘B"]),
                (Delete, &["⇧⌫"]),
                (RippleDelete, &["⌫"]),
                (ToolSelect, &["A"]),
                (ToolBlade, &["B"]),
                (ToolSlip, &["T"]),
                (ToolRoll, &["⇧T"]),
                (ToolHand, &["H"]),
                (ZoomIn, &["⌘="]),
                (ZoomOut, &["⌘−"]),
                (Fit, &["⇧Z"]),
                (PreviousEdit, &["↑", ";"]),
                (NextEdit, &["↓", "'"]),
                (PreviousKey, &["⌥;"]),
                (NextKey, &["⌥'"]),
                (Deselect, &["⇧⌘A"]),
            ],
        }
    }

    /// A command the preset says nothing about keeps Uncut's keys, without those the preset gives
    /// to another.
    pub fn keys(self, command: Command) -> Vec<String> {
        let own = self.own();
        let named = own.iter().find(|(it, _)| *it == command);
        let is_free = |key: &&&str| !own.iter().any(|(_, keys)| keys.contains(key));
        let keys: Vec<&str> = match named {
            Some((_, keys)) => keys.to_vec(),
            None => {
                let keys = command.default_keys().iter();
                keys.filter(is_free).copied().collect()
            }
        };
        keys.into_iter().map(str::to_string).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixed {
    /// The menu bar shows it.
    Menu,
    /// Something the mouse or the trackpad does.
    Pointer,
    /// It means this in one place only, which these words name.
    Place(&'static str),
}

/// What can't be given another key: what it does, its keys and why.
pub const FIXED: [(Group, &str, Keys, Fixed); 25] = {
    use Fixed::{Menu, Place, Pointer};
    use Group::{App, Edit, Timeline, View};
    [
        (Edit, "Select all", &["⌘A"], Menu),
        (Edit, "Copy", &["⌘C"], Menu),
        (Edit, "Cut", &["⌘X"], Menu),
        (Edit, "Paste at the playhead", &["⌘V"], Menu),
        (Edit, "Undo", &["⌘Z"], Menu),
        (Edit, "Redo", &["⇧⌘Z"], Menu),
        (
            Timeline,
            "Zoom around the pointer",
            &["⌘ scroll", "Pinch"],
            Pointer,
        ),
        (Timeline, "Scroll sideways", &["⇧ scroll"], Pointer),
        (
            Timeline,
            "Select a range, or one more",
            &["⇧ click", "⌘ click"],
            Pointer,
        ),
        (
            Timeline,
            "Mark in to out",
            &["⇧ drag on the ruler"],
            Pointer,
        ),
        (
            Timeline,
            "Menu of the selection",
            &["⇧F10"],
            Place("On the timeline"),
        ),
        (View, "Library", &["⇧⌘L"], Menu),
        (View, "Inspector", &["⇧⌘I"], Menu),
        (View, "Chat", &["⌥⌘L"], Menu),
        (View, "Timeline", &["⇧⌘T"], Menu),
        (View, "Chat view and back", &["⇧⌘F"], Menu),
        (View, "Chat view", &["⌥⌘1"], Menu),
        (View, "Edit view", &["⌥⌘2"], Menu),
        (View, "Timeline view", &["⌥⌘3"], Menu),
        (View, "Full screen", &["⌃⌘F"], Menu),
        (
            View,
            "Leave the picture on the whole screen",
            &["Esc"],
            Place("Only while the picture fills the screen"),
        ),
        (App, "Export", &["⌘E"], Menu),
        (App, "Settings", &["⌘,"], Menu),
        (App, "Close project", &["⌘W"], Menu),
        (App, "New window", &["⇧⌘N"], Menu),
    ]
};

const OF_THE_SYSTEM: [(&str, &str); 6] = [
    ("⌘N", "New project"),
    ("⌘O", "Open"),
    ("⌘Q", "Quit Uncut"),
    ("⌘H", "Hide Uncut"),
    ("⌥⌘H", "Hide others"),
    ("⌘M", "Minimise"),
];

/// What has a key that no command can take.
pub fn reserved(key: &str) -> Option<&'static str> {
    let menu = FIXED.iter().filter(|(.., why)| *why == Fixed::Menu);
    let mut menu = menu.filter(|(_, _, keys, _)| keys.contains(&key));
    let system = || OF_THE_SYSTEM.iter().find(|(it, _)| *it == key);
    let found = menu.next().map(|(_, does, ..)| *does);
    found.or_else(|| system().map(|(_, does)| *does))
}

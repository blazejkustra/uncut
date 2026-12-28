//! What cards ask the user for, and what is allowed when there is no window to show one in.

/// What a card is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks {
    /// Only the user themselves can answer it.
    Question,
    Edit,
    Export,
    Generate,
    Screen,
    Voice,
    Device,
    Brand,
    Read,
}

/// Where the user answers cards.
#[derive(Clone, Debug, Default)]
pub enum Cards {
    #[default]
    InWindow,
    /// Nowhere: what the user allowed beforehand is done, and the rest is refused at once.
    Nowhere(Vec<Asks>),
}

impl Asks {
    /// Those that can be allowed beforehand, with their words for a command line and what each is.
    const ALLOWABLE: [(Self, &'static str, &'static str); 8] = [
        (Self::Export, "export", "save the film as a video file"),
        (
            Self::Edit,
            "edit",
            "large edits: ones that remove something, cut by transcript, change the project's settings or shape, or have many changes",
        ),
        (
            Self::Generate,
            "generate",
            "generate media on the user's keys, which costs money",
        ),
        (Self::Screen, "screen", "record the screen or a window"),
        (
            Self::Voice,
            "voice",
            "clone a voice; the user confirms that they have the right to use it",
        ),
        (
            Self::Device,
            "device",
            "start a simulator or an emulator; needs the Argent plugin, which is in Uncut's Settings, Plugins",
        ),
        (
            Self::Brand,
            "brand",
            "change the colors or fonts that a brand kit has",
        ),
        (
            Self::Read,
            "read",
            "look at files outside the project that Uncut asks about",
        ),
    ];

    /// Without those that this computer can't do without a window.
    pub fn allowable() -> impl Iterator<Item = (Self, &'static str, &'static str)> {
        let all = Self::ALLOWABLE.into_iter();
        all.filter(|(asks, ..)| *asks != Self::Screen || cfg!(target_os = "macos"))
    }

    pub fn of_flag(flag: &str) -> Option<Self> {
        let mut known = Self::allowable();
        known.find(|(_, name, _)| *name == flag).map(|it| it.0)
    }

    pub fn flag(self) -> Option<&'static str> {
        let mut known = Self::allowable();
        known.find(|(asks, ..)| *asks == self).map(|it| it.1)
    }
}

impl Cards {
    /// None: the user is asked. Else whether it may be done, or why it is refused.
    pub(super) fn decide(&self, asks: Asks, what: &str) -> Option<Result<(), String>> {
        let Self::Nowhere(allowed) = self else {
            return None;
        };
        if allowed.contains(&asks) {
            return Some(Ok(()));
        }
        Some(Err(match asks.flag() {
            Some(flag) => format!(
                "Not done: \"{what}\" needs the user's yes, and Uncut runs without a window to ask them in. To allow it, the user adds --allow {flag} to the command of this MCP server and starts it again, or opens the project in Uncut and answers there. Tell them that. Don't try it again or get to the same result another way."
            ),
            None => "Uncut runs without a window, so nobody can answer this here. Ask the user in your own chat and wait for their answer.".to_string(),
        }))
    }
}

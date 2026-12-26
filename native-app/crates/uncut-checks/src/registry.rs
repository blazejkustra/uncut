//! Every rule by its id, in the order the checks run.

use std::borrow::Cow;

use crate::check::Severity;
use crate::context::Context;
use crate::rules::{Findings, canvas, framing, layout, motion, sound, text};

/// What a rule is about. The interface shows the title, the agent reads the description.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub id: &'static str,
    pub title: &'static str,
    pub description: Cow<'static, str>,
    pub severity: Severity,
}

pub(crate) struct BuiltIn {
    pub rule: Rule,
    pub check: fn(&Context, &mut Findings),
}

impl BuiltIn {
    fn to_rule(&self) -> Rule {
        self.rule.clone()
    }
}

/// Which rules run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RuleSet {
    /// What the interface shows: what the project alone can tell.
    #[default]
    Editor,
    /// What the agent and its critic read: also the layout of texts, the brand's colours and fonts.
    Agent,
}

const fn warn(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    check: fn(&Context, &mut Findings),
) -> BuiltIn {
    BuiltIn {
        rule: Rule {
            id,
            title,
            description: Cow::Borrowed(description),
            severity: Severity::Warn,
        },
        check,
    }
}

const fn info(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    check: fn(&Context, &mut Findings),
) -> BuiltIn {
    let mut built_in = warn(id, title, description, check);
    built_in.rule.severity = Severity::Info;
    built_in
}

pub(crate) static BUILT_IN: [BuiltIn; 21] = [
    warn(
        "text-read-time",
        "Time to read",
        "Every text stays fully on screen for at least words ÷ 3 seconds (2 s minimum), counted after its in move.",
        text::read_time,
    ),
    warn(
        "last-text-hold",
        "Last text holds",
        "The last text of the video stays fully on screen for at least 3 seconds.",
        text::last_text_hold,
    ),
    warn(
        "late-text",
        "No new text at the very end",
        "No text starts in the last 2 seconds of the video.",
        text::late_text,
    ),
    warn(
        "trailing-period",
        "No trailing period",
        "Titles, captions and labels don't end with a period; a line break separates two thoughts.",
        text::trailing_period,
    ),
    warn(
        "dot-separators",
        "No dots between words",
        "No ·, • or * between words: list with commas or line breaks.",
        text::dot_separators,
    ),
    warn(
        "filler-phrases",
        "No filler phrases",
        "No lines that could sit under any product (seamlessly, seamless, effortlessly, effortless, unlock…).",
        text::filler_phrases,
    ),
    warn(
        "frame-one",
        "Hook on frame 1",
        "Frame 1 is the thumbnail and what autoplay shows muted: it should show the video, not black or a fade from black.",
        motion::frame_one,
    ),
    warn(
        "crowded-text",
        "Few texts at once",
        "At most two texts on screen at the same time (a footnote in the Footnote look at its size or smaller, the disclosure line, doesn't count).",
        text::crowded_text,
    ),
    warn(
        "one-typeface",
        "One typeface",
        "Text uses one typeface family (a mono face for code or labels is fine).",
        text::one_typeface,
    ),
    warn(
        "small-text",
        "Readable on a phone",
        "Text is at least 28 px tall on a 1080 px canvas (scaled to the canvas), so it reads at phone size.",
        text::small_text,
    ),
    warn(
        "text-edge",
        "Inside the safe area",
        "Text keeps clear of the frame's edges (about half the safe margin at least).",
        text::text_edge,
    ),
    warn(
        "one-speed",
        "One footage speed",
        "Footage plays at one constant speed; cutting idle time is fine, mixing speeds isn't.",
        motion::one_speed,
    ),
    info(
        "same-entrance",
        "Varied entrances",
        "Three or more texts that all enter with the same move read as a template.",
        motion::same_entrance,
    ),
    info(
        "long-transition",
        "Short transitions",
        "Cuts are hard or very short crossfades (1 s at most).",
        motion::long_transition,
    ),
    warn(
        "blank-gap",
        "No blank stretches",
        "Nothing shows black in the middle of the video.",
        motion::blank_gap,
    ),
    warn(
        "camera-framing",
        "One framing per camera",
        "Clips of one camera take on a track show the person the same size and in the same place.",
        framing::camera_framing,
    ),
    info(
        "silent",
        "Has sound",
        "A video gets an audio track: music at about −16 LUFS or the footage's own sound.",
        sound::silent,
    ),
    warn(
        "music-fades",
        "Music fades in and out",
        "Music that starts with the video or plays to its end fades in or out instead of starting or stopping cold.",
        sound::music_fades,
    ),
    info(
        "music-ducking",
        "Music ducks under speech",
        "A music bed playing under a voice is ducked (audio.duck) so the voice stays clear.",
        sound::music_ducking,
    ),
    warn(
        "sound",
        "Sound design",
        "Sound effects are few and earn their place: at most 4 in any 10 s, each on something that changes on screen, the same file at most 2 times, one big hit per 15 s, 6 to 12 dB under the music, no clicks on text, no meme sounds unless asked, and music whose tempo fits the cutting.",
        sound::sound_design,
    ),
    info(
        "canvas-format",
        "Canvas for the feed",
        "Phone feeds show 4:5 (1080×1350) biggest; 16:9 suits YouTube, decks and sites.",
        canvas::canvas_format,
    ),
];

pub(crate) static LAYOUT: [BuiltIn; 4] = [
    warn(
        "layout-off-canvas",
        "Inside the frame",
        "A text box or a still clip's box doesn't run off the canvas.",
        layout::off_canvas,
    ),
    warn(
        "layout-off-centre",
        "Centred text is centred",
        "A text aligned center sits in the middle of the frame (or clearly elsewhere on purpose).",
        layout::off_centre,
    ),
    warn(
        "layout-word-overflow",
        "Words fit their box",
        "No word is wider than its text box (it would spill out of the box or its background).",
        layout::word_overflow,
    ),
    warn(
        "layout-round-text-box",
        "No round text boxes",
        "A text background with a radius of half its height is a pill, not a circle: a round button or badge is a graphic.",
        layout::round_text_box,
    ),
];

pub(crate) static BRAND: Rule = Rule {
    id: "brand-colours",
    title: "Brand colours",
    description: Cow::Borrowed("Colours come from the brand kit."),
    severity: Severity::Warn,
};

pub(crate) static FONTS: Rule = Rule {
    id: "font-missing",
    title: "Fonts are there",
    description: Cow::Borrowed(
        "Every font a text, the theme or a graphic asks for is bundled, in the brand kit or installed, so nothing falls back to another font.",
    ),
    severity: Severity::Warn,
};

impl RuleSet {
    /// The app's own rules, in the order they run. `kit` is the name of the project's brand kit:
    /// without one there is no rule about its colours.
    pub fn rules(self, kit: Option<&str>) -> Vec<Rule> {
        let mut rules: Vec<_> = BUILT_IN.iter().map(BuiltIn::to_rule).collect();
        if self == Self::Agent {
            rules.extend(kit.map(|kit| Rule {
                description: format!("Colours come from the brand kit \"{kit}\".").into(),
                ..BRAND.clone()
            }));
            rules.extend(LAYOUT.iter().map(BuiltIn::to_rule));
            rules.push(FONTS.clone());
        }
        rules
    }
}

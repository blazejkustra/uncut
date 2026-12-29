//! What the names of tracks, sounds and files say about them.

use std::sync::LazyLock;

use uncut_compat::pattern::Regex;
use uncut_model::Media;

use super::catalogue::{Bundled, bundled_sound};
use crate::text::built_in;

static MUSIC: LazyLock<Regex> =
    LazyLock::new(|| built_in(r"\b(music|song|bed|lo-?fi|cozy|beat|soundtrack)\b"));
static SPEECH: LazyLock<Regex> = LazyLock::new(|| {
    built_in(
        r"\b(voice|vo|voiceover|voice-over|narration|narrator|speech|talk|talking|interview|dialog(ue)?|podcast)\b",
    )
});
static EFFECT: LazyLock<Regex> = LazyLock::new(|| {
    built_in(
        r"\b(sfx|fx|whoosh|swoosh|swish|whip|click|tap|pop|boom|hit|impact|riser|rise|ding|chime|glitch|notification|swipe|thud|stinger|sting|blip|beep|typing|keyboard)\b",
    )
});
static EFFECT_TRACK: LazyLock<Regex> =
    LazyLock::new(|| built_in(r"\b(sfx|fx|effects?|sound effects?)\b"));
static MEME: LazyLock<Regex> = LazyLock::new(|| {
    built_in(
        r"\b(bruh|airhorn|air horn|scratch|trombone|crickets|laugh|laughter|applause|vine|fahh?|oof|meme)\b",
    )
});
static HIT: LazyLock<Regex> =
    LazyLock::new(|| built_in(r"\b(boom|impact|hit|thud|slam|bass drop)\b"));
static KEYBOARD: LazyLock<Regex> = LazyLock::new(|| {
    built_in(r"\b(typing|keyboard|keys|keystrokes?|key ?(press|stroke)e?s?|typewriter)\b")
});
static TEMPO: LazyLock<Regex> = LazyLock::new(|| built_in(r"(?:^|[^0-9])(\d{2,3})\s*-?\s*bpm\b"));

/// Letters that name a kind anywhere in a word.
const WHOOSH_PARTS: [&str; 7] = [
    "whoosh",
    "swoosh",
    "swish",
    "whip",
    "swipe",
    "transition",
    "glitch",
];
const RISER_PARTS: [&str; 3] = ["riser", "rise", "build"];
const UI_PARTS: [&str; 10] = [
    "click",
    "tap",
    "pop",
    "ding",
    "chime",
    "blip",
    "beep",
    "notification",
    "typing",
    "keyboard",
];
/// The one bundled meme that counts as a hit.
const DRAMATIC_BOOM: &str = "dramatic-boom";

/// A sound effect's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SfxKind {
    Whoosh,
    Riser,
    Ui,
    Hit,
    Meme,
    Other,
}

impl SfxKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Whoosh => "whoosh",
            Self::Riser => "riser",
            Self::Ui => "ui",
            Self::Hit => "hit",
            Self::Meme => "meme",
            Self::Other => "other",
        }
    }
}

/// What the name and the file of a media say.
#[derive(Clone, Copy)]
pub(crate) struct SoundName {
    pub is_music: bool,
    pub is_speech: bool,
    pub is_effect: bool,
    pub is_keyboard: bool,
    pub kind: SfxKind,
    pub tempo: Option<f64>,
    pub bundled: Option<&'static Bundled>,
}

impl SoundName {
    pub fn of(media: &Media) -> Self {
        let path = media.path.to_ascii_lowercase();
        let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
        let name = media.name.to_ascii_lowercase();
        let both = format!("{file} {name}");
        let bundled = bundled_sound(&media.path);
        let is_typing = bundled.is_some_and(|sound| sound.category == "typing");
        Self {
            is_music: MUSIC.is_match(file),
            is_speech: SPEECH.is_match(&name),
            is_effect: EFFECT.is_match(file) || EFFECT.is_match(&name) || MEME.is_match(file),
            is_keyboard: is_typing || KEYBOARD.is_match(&both.replace(['-', '_', '.'], " ")),
            kind: kind_of(&both, bundled),
            tempo: tempo_in(&format!("{name} {file}")),
            bundled,
        }
    }
}

pub(crate) fn is_music(name: &str) -> bool {
    MUSIC.is_match(&name.to_ascii_lowercase())
}

pub(crate) fn is_speech(name: &str) -> bool {
    SPEECH.is_match(&name.to_ascii_lowercase())
}

pub(crate) fn is_effect_track(name: &str) -> bool {
    EFFECT_TRACK.is_match(&name.to_ascii_lowercase())
}

fn kind_of(names: &str, bundled: Option<&Bundled>) -> SfxKind {
    let category = bundled.map_or("", |sound| sound.category.as_str());
    let has = |parts: &[&str]| parts.iter().any(|part| names.contains(part));
    if bundled.is_some_and(|sound| sound.category == "meme" && sound.id == DRAMATIC_BOOM) {
        return SfxKind::Hit;
    }
    if matches!(category, "meme" | "crowd") || MEME.is_match(names) {
        return SfxKind::Meme;
    }
    let is_whoosh = matches!(category, "whoosh" | "transition" | "swipe" | "glitch");
    if is_whoosh || has(&WHOOSH_PARTS) {
        return SfxKind::Whoosh;
    }
    if category == "riser" || has(&RISER_PARTS) {
        return SfxKind::Riser;
    }
    if category == "impact" || HIT.is_match(names) {
        return SfxKind::Hit;
    }
    let is_ui = matches!(
        category,
        "ui" | "notification" | "pop" | "success" | "typing"
    );
    if is_ui || has(&UI_PARTS) {
        return SfxKind::Ui;
    }
    SfxKind::Other
}

/// "Lofi loop 75 BPM", "beat-120bpm.mp3".
fn tempo_in(names: &str) -> Option<f64> {
    let tempo = TEMPO.captures(names)?.get(1)?.as_str().parse().ok()?;
    (40.0..=240.0).contains(&tempo).then_some(tempo)
}

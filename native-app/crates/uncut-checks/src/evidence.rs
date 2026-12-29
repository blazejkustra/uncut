//! What a check needs and the project doesn't say.

use std::collections::HashSet;
use std::fmt;

use uncut_model::Id;

/// Answers from those who looked: at sounds, fonts, graphics and the brand kit. `None` means that
/// nobody has, which is never the same as "nothing found".
pub trait Evidence {
    /// The media with a transcript that has words.
    fn speech_media(&self) -> Option<&HashSet<Id>>;
    /// The media with sound that have no transcript, when only some of them have one.
    fn unheard_media(&self) -> Option<&HashSet<Id>> {
        None
    }
    /// `Some(None)` for a project without a brand kit.
    fn brand(&self) -> Option<Option<&BrandPalette>>;
    /// Whether a font family is bundled, in the brand kit or installed.
    fn has_font(&self, family: &str) -> Option<bool>;
    /// Whether these words have emoji and no font here draws them in colour.
    fn lacks_emoji(&self, _words: &str) -> bool {
        false
    }
    /// Letters of these words that their font lacks. It is named as in a style.
    fn stand_ins(&self, _font: Option<&str>, _words: &str) -> Vec<StandIn> {
        Vec::new()
    }
    /// The computer that draws the picture, when it is known.
    fn machine(&self) -> Option<Machine> {
        None
    }
    /// The fonts the graphic of a file asks for.
    fn graphic_fonts(&self, src: &str) -> Option<GraphicFonts>;
}

/// Letters that another font draws.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StandIn {
    pub lacking: String,
    /// None where no font has them.
    pub family: Option<String>,
    pub letters: Vec<String>,
}

/// Nobody has looked at anything.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoEvidence;

impl Evidence for NoEvidence {
    fn speech_media(&self) -> Option<&HashSet<Id>> {
        None
    }

    fn brand(&self) -> Option<Option<&BrandPalette>> {
        None
    }

    fn has_font(&self, _family: &str) -> Option<bool> {
        None
    }

    fn graphic_fonts(&self, _src: &str) -> Option<GraphicFonts> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Machine {
    /// As a finding calls it.
    pub name: &'static str,
    /// Whether it has the fonts of the Mac's system, which older projects are set in.
    pub has_system_fonts: bool,
}

/// The colours of a brand kit, as it writes them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrandPalette {
    pub kit: String,
    pub colours: Vec<String>,
}

/// Plain names, without quotes and single-spaced.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GraphicFonts {
    /// The first family of every list of fonts it names.
    pub asked: Vec<String>,
    /// The families it brings along itself.
    pub own: Vec<String>,
}

/// Evidence a check asked for and nobody had.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Missing {
    SpeechMedia,
    BrandKit,
    Font(String),
    GraphicFonts(String),
}

impl fmt::Display for Missing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SpeechMedia => formatter.write_str(
                "no transcript says which media hold speech, so only names and captions were used",
            ),
            Self::BrandKit => formatter.write_str("the brand kit hasn't been read"),
            Self::Font(family) => {
                write!(
                    formatter,
                    "nobody has looked whether the font \"{family}\" is there"
                )
            }
            Self::GraphicFonts(src) => {
                write!(
                    formatter,
                    "the fonts of the graphic {src} haven't been read"
                )
            }
        }
    }
}

/// A rule that couldn't look at everything. Its silence doesn't mean that all is well.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Gap {
    pub rule: String,
    pub missing: Missing,
}

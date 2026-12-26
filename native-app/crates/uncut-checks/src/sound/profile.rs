use uncut_compat::number::to_text;

/// How strict the sound check is. It follows from the brief: what kind of video it is and what the
/// user asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SoundProfile {
    /// A promo or product video. Too many or too loud effects fail a review.
    #[default]
    Strict,
    /// The same numbers, as findings only.
    Standard,
    /// Meme, gaming, social and music edits, which may want dense, loud effects.
    Loose,
    /// A motion film: a soft effect on every press, drag and morph.
    Ui,
    /// The user asked for the music only.
    Music,
    Off,
}

pub(crate) struct Limits {
    /// Effects that start in any 10 s.
    pub per_10_seconds: f64,
    /// The same file this many times or more is a finding.
    pub repeats: usize,
    /// Big hits in any 15 s.
    pub hits: usize,
    /// How far under the music an effect sits. Negative: how far over it may be.
    pub under_db: f64,
    /// Clicks on texts and meme sounds are noted.
    pub is_picky: bool,
}

const STRICT: Limits = Limits {
    per_10_seconds: 4.0,
    repeats: 3,
    hits: 1,
    under_db: 6.0,
    is_picky: true,
};

impl SoundProfile {
    pub const ALL: [Self; 6] = [
        Self::Strict,
        Self::Standard,
        Self::Loose,
        Self::Ui,
        Self::Music,
        Self::Off,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Standard => "standard",
            Self::Loose => "loose",
            Self::Ui => "ui",
            Self::Music => "music",
            Self::Off => "off",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|profile| profile.as_str() == text)
    }

    /// None without any limits.
    pub(crate) fn limits(self) -> Option<Limits> {
        match self {
            Self::Strict | Self::Standard => Some(STRICT),
            Self::Loose => Some(Limits {
                per_10_seconds: 12.0,
                repeats: 8,
                hits: 4,
                under_db: -3.0,
                is_picky: false,
            }),
            Self::Ui => Some(Limits {
                per_10_seconds: 24.0,
                repeats: 1000,
                hits: 2,
                ..STRICT
            }),
            Self::Music => Some(Limits {
                per_10_seconds: 0.0,
                hits: 0,
                ..STRICT
            }),
            Self::Off => None,
        }
    }

    /// The profile in a few words.
    pub fn describe(self) -> String {
        let Some(limits) = self.limits() else {
            return "off: no limits on sound effects".to_owned();
        };
        let level = if limits.under_db > 0.0 {
            format!("{} dB under the music", to_text(limits.under_db))
        } else {
            format!("up to {} dB over the music", to_text(-limits.under_db))
        };
        let most = to_text(limits.per_10_seconds);
        let excess = match self {
            Self::Music => {
                return "music only (the user's request): no sound effects; the sound is the music, judged on its tempo fitting the cutting and the cuts and big moments landing on its beats; an added effect is a finding, a press or a move without one never is".to_owned();
            }
            Self::Ui => {
                return format!(
                    "ui: one soft effect per real cursor press, drag or morph (at most {most} in any 10 s), {level}, no meme sounds; a finding, never a blocker"
                );
            }
            Self::Strict => "too many or too loud fails a review",
            _ => "too many or too loud is a finding",
        };
        let name = self.as_str();
        format!("{name}: at most {most} effects in any 10 s, {level}; {excess}")
    }
}

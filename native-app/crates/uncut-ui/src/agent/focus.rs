//! What an agent of a project keeps to.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    General,
    Cuts,
    Graphics,
    Look,
    Sound,
    Captions,
}

impl Focus {
    pub const ALL: [Self; 6] = [
        Self::General,
        Self::Cuts,
        Self::Graphics,
        Self::Look,
        Self::Sound,
        Self::Captions,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Cuts => "Cuts",
            Self::Graphics => "Graphics",
            Self::Look => "Look",
            Self::Sound => "Sound",
            Self::Captions => "Captions",
        }
    }

    pub fn meaning(self) -> &'static str {
        match self {
            Self::General => "Anything in the edit",
            Self::Cuts => "Order, cuts and pacing",
            Self::Graphics => "Titles, text and graphics",
            Self::Look => "Effects, colour and movement",
            Self::Sound => "Music, volume and fades",
            Self::Captions => "Captions and subtitles",
        }
    }
}

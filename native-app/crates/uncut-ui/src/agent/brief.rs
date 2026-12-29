//! The topics of a film's brief, as words that the user can change.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Film,
    Kind,
    Audience,
    Length,
    Shape,
    Look,
    Assets,
    Never,
    Delivers,
    Notes,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub topic: Topic,
    /// A list has one entry on each line. A kind is one of [`KINDS`].
    pub value: String,
}

/// The kinds of film that reviews know, and their names.
pub const KINDS: [(&str, &str); 11] = [
    ("launch-promo", "Launch promo"),
    ("product-demo", "Product demo"),
    ("tutorial", "Tutorial"),
    ("talk", "Talk"),
    ("vlog", "Vlog"),
    ("social", "Social cut-down"),
    ("explainer", "Explainer"),
    ("music-video", "Music video"),
    ("meme", "Meme edit"),
    ("gaming", "Gaming clip"),
    ("other", "Other"),
];

impl Topic {
    pub const ALL: [Self; 10] = [
        Self::Film,
        Self::Kind,
        Self::Audience,
        Self::Length,
        Self::Shape,
        Self::Look,
        Self::Assets,
        Self::Never,
        Self::Delivers,
        Self::Notes,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Film => "Film",
            Self::Kind => "Kind",
            Self::Audience => "For",
            Self::Length => "Length",
            Self::Shape => "Shape",
            Self::Look => "Look",
            Self::Assets => "Made of",
            Self::Never => "Never",
            Self::Delivers => "Delivers",
            Self::Notes => "Notes",
        }
    }

    pub fn is_list(self) -> bool {
        matches!(
            self,
            Self::Shape | Self::Assets | Self::Never | Self::Delivers
        )
    }
}

impl Fact {
    /// None when there is nothing to say.
    pub fn in_words(&self) -> Option<String> {
        let lines: Vec<_> = lines(&self.value).collect();
        let words = match self.topic {
            Topic::Kind => {
                let kind = KINDS.iter().find(|(kind, _)| *kind == self.value)?;
                kind.1.to_string()
            }
            Topic::Never => lines.join(". "),
            topic if topic.is_list() => lines.join(", "),
            _ => self.value.trim().to_string(),
        };
        (!words.is_empty()).then_some(words)
    }
}

pub fn lines(value: &str) -> impl Iterator<Item = &str> {
    value.lines().map(str::trim).filter(|line| !line.is_empty())
}

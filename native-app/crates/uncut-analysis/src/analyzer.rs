//! What can be analysed, and what people call it.

/// One pass over a file. Loudness also finds the silences, and video finds all there is to know of
/// the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Analyzer {
    Loudness,
    Video,
    Transcript,
    Beats,
}

const NAMES: [(&str, Analyzer); 12] = [
    ("loudness", Analyzer::Loudness),
    ("silence", Analyzer::Loudness),
    ("video", Analyzer::Video),
    ("shots", Analyzer::Video),
    ("motion", Analyzer::Video),
    ("stability", Analyzer::Video),
    ("transcript", Analyzer::Transcript),
    ("transcription", Analyzer::Transcript),
    ("beats", Analyzer::Beats),
    ("rhythm", Analyzer::Beats),
    ("onsets", Analyzer::Beats),
    ("tempo", Analyzer::Beats),
];

const AVAILABLE: &str = r#"Available now: loudness (also gives the silences; "silence" means the same), video (cuts, shake, blur, exposure and frozen stretches; "shots", "motion" and "stability" mean the same) transcript (the speech, transcribed on this Mac) and beats (tempo, beats and onsets; "rhythm", "onsets" and "tempo" mean the same)."#;

impl Analyzer {
    pub const ALL: [Self; 4] = [Self::Loudness, Self::Video, Self::Transcript, Self::Beats];

    /// Its name in the cache, the jobs and the API.
    pub fn name(self) -> &'static str {
        match self {
            Self::Loudness => "loudness",
            Self::Video => "video",
            Self::Transcript => "transcript",
            Self::Beats => "beats",
        }
    }

    /// By its own name.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|analyzer| analyzer.name() == name)
    }

    /// It goes up when the results change, so those of an older Uncut are made again.
    pub(crate) fn version(self) -> u32 {
        match self {
            Self::Video => 3,
            Self::Loudness | Self::Transcript | Self::Beats => 2,
        }
    }

    /// The analyzers someone asked for, each once. None asked for is the loudness, which is quick.
    /// The error is a sentence.
    pub fn asked<'a>(
        names: Option<impl IntoIterator<Item = &'a str>>,
    ) -> Result<Vec<Self>, String> {
        let Some(names) = names else {
            return Ok(vec![Self::Loudness]);
        };
        let mut asked = Vec::new();
        for name in names {
            let known = NAMES.iter().find(|(known, _)| *known == name);
            let analyzer = known.map(|(_, analyzer)| *analyzer);
            let analyzer = analyzer.ok_or_else(|| refusal(name))?;
            if !asked.contains(&analyzer) {
                asked.push(analyzer);
            }
        }
        if asked.is_empty() {
            return Err(r#"analyzers must be a non-empty list, e.g. ["loudness"]."#.to_owned());
        }
        Ok(asked)
    }
}

fn refusal(name: &str) -> String {
    if name == "description" {
        format!("{name} (descriptions) isn't available yet. {AVAILABLE}")
    } else {
        format!("There's no analyzer \"{name}\". {AVAILABLE}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_mean_the_same_are_one_analysis() {
        let asked = |names: &[&'static str]| Analyzer::asked(Some(names.iter().copied()));
        assert_eq!(
            asked(&["silence", "shots", "loudness", "tempo"]),
            Ok(vec![Analyzer::Loudness, Analyzer::Video, Analyzer::Beats])
        );
        assert_eq!(
            Analyzer::asked(None::<[&str; 0]>),
            Ok(vec![Analyzer::Loudness])
        );
        assert!(asked(&[]).unwrap_err().starts_with("analyzers must be"));
        let refused = asked(&["description"]).unwrap_err();
        assert!(refused.starts_with("description (descriptions) isn't available yet."));
        assert!(
            asked(&["x"])
                .unwrap_err()
                .starts_with("There's no analyzer \"x\".")
        );
    }
}

use std::sync::Arc;

use serde_json::Value;
use uncut_model::{CaptionWord, JsonField};

use crate::Envelope;

/// From one moment to another, in seconds of a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub start: f64,
    pub end: f64,
}

/// A sentence or a part of one, as the speech model heard it.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeechSegment {
    pub start: f64,
    pub end: f64,
    /// Its first word and the one after its last.
    pub words: (usize, usize),
}

/// Whether the sound is quiet right before and right after a word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Quiet {
    pub before: bool,
    pub after: bool,
}

/// The words of a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transcript {
    pub words: Vec<CaptionWord>,
    /// Of each word, when the analysis placed the words by their sound. A transcript of an older
    /// Uncut only has the times the speech model guessed.
    pub quiets: Option<Vec<Quiet>>,
    /// Whether an older Uncut made it, so that reading the sound again places the words.
    pub has_old_times: bool,
    /// `en`, `pl`.
    pub language: Option<String>,
    /// The length of the file.
    pub seconds: Option<f64>,
    pub segments: Vec<SpeechSegment>,
}

/// Everything known of what is said in a media: its words, and what its sound says about where they
/// begin and end.
#[derive(Clone, Debug, Default)]
pub struct Speech {
    pub transcript: Transcript,
    /// None when nobody has measured the sound.
    pub silences: Option<Vec<Stretch>>,
    pub envelope: Option<Arc<Envelope>>,
    /// Whether the loudness has been analysed. A cut first waits for that.
    pub is_measured: bool,
}

impl Stretch {
    pub fn new(start: f64, end: f64) -> Self {
        Self { start, end }
    }

    pub fn from_value(value: &Value) -> Option<Self> {
        Some(Self::new(value["start"].as_f64()?, value["end"].as_f64()?))
    }

    /// Those in a list of `{start, end}`.
    pub fn list_from(value: &Value) -> Option<Vec<Self>> {
        let list = value.as_array()?;
        Some(list.iter().filter_map(Self::from_value).collect())
    }
}

impl Quiet {
    /// As the analysis keeps it: 1 for quiet before the word, 2 for after it, 3 for both.
    pub fn to_stored(self) -> u8 {
        u8::from(self.before) + 2 * u8::from(self.after)
    }

    fn from_stored(stored: &Value) -> Option<Self> {
        let sides = stored.as_u64()?;
        Some(Self {
            before: sides & 1 != 0,
            after: sides & 2 != 0,
        })
    }
}

impl SpeechSegment {
    fn from_value(value: &Value) -> Option<Self> {
        let at = |place: usize| value["words"][place].as_u64().map(|index| index as usize);
        Some(Self {
            start: value["start"].as_f64()?,
            end: value["end"].as_f64()?,
            words: (at(0)?, at(1)?),
        })
    }
}

impl Transcript {
    /// Of a cached transcript. None for a file without sound.
    pub fn from_analysis(result: &Value) -> Option<Self> {
        if result["hasAudio"] != true {
            return None;
        }
        let list = |key: &str| result[key].as_array().into_iter().flatten();
        let words = list("words").filter_map(|word| CaptionWord::from_value(word.clone()).ok());
        let quiets = list("words").map(|word| Quiet::from_stored(&word["q"]));
        let words: Vec<_> = words.collect();
        Some(Self {
            quiets: quiets
                .collect::<Option<Vec<_>>>()
                .filter(|quiets| quiets.len() == words.len()),
            has_old_times: result.get("placed").is_none(),
            words,
            language: result["language"].as_str().map(str::to_owned),
            seconds: result["seconds"].as_f64(),
            segments: list("segments")
                .filter_map(SpeechSegment::from_value)
                .collect(),
        })
    }
}

impl Speech {
    pub fn of(transcript: Transcript) -> Self {
        Self {
            transcript,
            ..Self::default()
        }
    }

    /// From the cached results of the transcript and, when there is one, the loudness.
    pub fn from_analyses(transcript: &Value, loudness: Option<&Value>) -> Option<Self> {
        let transcript = Transcript::from_analysis(transcript)?;
        let sound = loudness.filter(|loudness| loudness["hasAudio"] == true);
        Some(Self {
            transcript,
            silences: sound.and_then(|sound| Stretch::list_from(&sound["silence"]["ranges"])),
            envelope: sound
                .and_then(|sound| Envelope::from_stored(&sound["envelope"]))
                .map(Arc::new),
            is_measured: loudness.is_some(),
        })
    }
}

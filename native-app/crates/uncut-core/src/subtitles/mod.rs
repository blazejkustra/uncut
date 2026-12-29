//! Subtitle files: the captions and subtitles of a project written as SRT or WebVTT, and such files
//! read into texts on the timeline.

mod decode;
mod import;
mod languages;
mod read;
mod write;

pub use decode::decode;
pub use import::ImportedCues;
pub use languages::{LANGUAGES, SubtitleLanguage, language_named, language_tag};
pub use read::{MOST_CUES, ReadSubtitles, TimedText, read_subtitles};
pub use write::{Cue, cues_in, cues_of, time_text, without_overlaps, write_subtitles};

use uncut_model::{Track, TrackKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubtitleFormat {
    Srt,
    /// WebVTT.
    Vtt,
}

impl SubtitleFormat {
    /// By the ending of a file's name.
    pub fn of_name(name: &str) -> Option<Self> {
        let file = name.rsplit(['/', '\\']).next()?;
        let (_, ending) = file.rsplit_once('.')?;
        match ending.to_lowercase().as_str() {
            "srt" => Some(Self::Srt),
            "vtt" => Some(Self::Vtt),
            _ => None,
        }
    }

    pub fn ending(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Vtt => "vtt",
        }
    }
}

const TRACK_NAME: &str = "Subtitles";

/// Whether the texts of a track are subtitles.
pub fn is_subtitle_track(track: &Track) -> bool {
    let rest = track.name.strip_prefix(TRACK_NAME);
    let goes_on = |rest: &str| {
        let next = rest.chars().next();
        next.is_some_and(|next| next.is_ascii_alphanumeric() || next == '_')
    };
    track.kind == TrackKind::Text && rest.is_some_and(|rest| !goes_on(rest))
}

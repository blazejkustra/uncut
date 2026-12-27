//! The timeline as other editors read it: FCPXML for Final Cut Pro and DaVinci Resolve, an EDL with
//! the cuts of the main track, and FCPXML read back.

mod edl;
mod fcpxml;
mod formats;
mod import;
mod losses;
mod part;
mod read;
mod settle;
mod xml;

pub use import::{MediaRef, NOT_EMPTY, TimelineImport, import_timeline};
pub use read::{MOST_CLIPS, TimelineClip, TimelineFile, TimelineSource, read_fcpxml};
pub use settle::{KnownMedia, SettledImport, canvas_of, check_lanes, settle_import};

use uncut_model::{Media, MediaKind, Project};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimelineFormat {
    Fcpxml,
    /// CMX 3600.
    Edl,
}

/// A timeline as the text of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenTimeline {
    pub text: String,
    /// What the file can't carry, a sentence each.
    pub warnings: Vec<String>,
}

impl TimelineFormat {
    /// By the ending of a file's name.
    pub fn of_name(name: &str) -> Option<Self> {
        let file = name.rsplit('/').next()?;
        let (stem, ending) = file.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        match ending.to_lowercase().as_str() {
            "fcpxml" => Some(Self::Fcpxml),
            "edl" => Some(Self::Edl),
            _ => None,
        }
    }

    pub fn ending(self) -> &'static str {
        match self {
            Self::Fcpxml => "fcpxml",
            Self::Edl => "edl",
        }
    }
}

/// What a timeline says of a file beyond what its project knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    pub path: String,
    pub channels: u16,
    /// Samples of sound a second.
    pub rate: u32,
}

impl SourceFile {
    /// With the sound that most files have.
    pub fn new(path: String) -> Self {
        Self {
            path,
            channels: 2,
            rate: 48_000,
        }
    }
}

/// Writes a project without sequences. `file` is asked about the media that the timeline plays.
pub fn write_timeline(
    project: &Project,
    format: TimelineFormat,
    file: impl Fn(&Media) -> SourceFile,
) -> WrittenTimeline {
    match format {
        TimelineFormat::Fcpxml => fcpxml::write(project, &file),
        TimelineFormat::Edl => edl::write(project, &file),
    }
}

/// A video that nobody looked at may have sound.
fn has_sound(media: &Media) -> bool {
    let probe = media.probe.as_ref();
    let is_silent = probe.is_some_and(|probe| probe.has_audio == Some(false));
    match media.kind {
        MediaKind::Audio => true,
        MediaKind::Video => !is_silent,
        MediaKind::Image => false,
    }
}

//! The timeline as other editors read it: FCPXML for Final Cut Pro and DaVinci Resolve, an EDL with
//! the cuts of the main track, and FCPXML read back.

mod edl;
mod fcpxml;
mod import;
mod losses;
mod read;
mod settle;
mod xml;

pub use import::{MediaRef, NOT_EMPTY, TimelineImport, import_timeline};
pub use read::{MOST_CLIPS, TimelineClip, TimelineFile, TimelineSource, read_fcpxml};
pub use settle::{KnownMedia, SettledImport, canvas_of, check_lanes, settle_import};

use uncut_model::{Media, Project};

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

/// Writes a project without sequences. `path` says where a media's file is.
pub fn write_timeline(
    project: &Project,
    format: TimelineFormat,
    path: impl Fn(&Media) -> String,
) -> WrittenTimeline {
    match format {
        TimelineFormat::Fcpxml => fcpxml::write(project, &path),
        TimelineFormat::Edl => edl::write(project, &path),
    }
}

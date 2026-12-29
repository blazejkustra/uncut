//! What the process that looks is told, and what it answers a line at a time.

use std::ops::Range;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uncut_analysis::vision::{SeenFiles, name_of};
use uncut_core::clip_box::Rect;
use uncut_core::plan::{Mark, TrackedFrame};
use uncut_core::vision::Need;
use uncut_media::MediaError;
use uncut_media::tools::{Reins, follow};

use super::{Looker, NEEDS_A_MAC};
use crate::copies::runs::NoCopy;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Order {
    pub project: PathBuf,
    pub media: String,
    pub key: String,
    /// The footage.
    pub path: PathBuf,
    pub task: Task,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Task {
    Mattes {
        /// By the name in their files.
        needs: String,
        steps: Range<u32>,
    },
    Faces {
        steps: Range<u32>,
    },
    Lead {
        steps: Range<u32>,
    },
    /// All people and where they are.
    Everybody {
        steps: Range<u32>,
    },
    Track {
        start: f64,
        end: f64,
        area: [f64; 4],
    },
    /// Whether there are any.
    People {
        seconds: Vec<f64>,
    },
}

/// A frame of the footage, and the box of the object unless it was lost there.
pub(super) type TrackLine = (f64, Option<[f64; 4]>);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Told {
    At(f64),
    Tracked(Vec<TrackLine>),
    People(bool),
    Failed(String),
}

impl Task {
    pub fn mattes(needs: Need, steps: Range<u32>) -> Self {
        Self::Mattes {
            needs: name_of(needs).to_owned(),
            steps,
        }
    }

    pub fn track(mark: &Mark) -> Self {
        Self::Track {
            start: mark.start,
            end: mark.end,
            area: sides(mark.area),
        }
    }
}

impl Order {
    pub fn new(files: &SeenFiles, path: &Path, task: Task) -> Self {
        Self {
            project: files.project.clone(),
            media: files.media.clone(),
            key: files.key.clone(),
            path: path.to_path_buf(),
            task,
        }
    }
}

pub(super) fn sides(area: Rect) -> [f64; 4] {
    [area.x, area.y, area.w, area.h]
}

pub(super) fn area_of([x, y, w, h]: [f64; 4]) -> Rect {
    Rect { x, y, w, h }
}

/// What the process found, besides the files it wrote.
#[derive(Default)]
pub(super) struct Found {
    pub tracked: Vec<TrackedFrame>,
    pub has_people: bool,
}

/// Has a process of its own look at the footage, and tells the second it has come to. Blocks.
pub(super) fn follow_order(
    looker: &Looker,
    order: &Order,
    reins: &Reins,
    on_seconds: &mut dyn FnMut(f64),
) -> Result<Found, NoCopy> {
    let program = looker.program.ok_or_else(|| failed(NEEDS_A_MAC))?;
    let order = serde_json::to_string(order);
    let order = order.map_err(|_| failed("The path of this footage can't be read."))?;
    let command = looker.tools.other_program(program);
    let mut command = command.map_err(|error| failed(&error.to_string()))?;
    command.arg(ARGUMENT).arg(order);

    let mut tracked = Vec::new();
    let mut has_people = false;
    let mut why = None;
    let mut hear = |line: &str| match serde_json::from_str(line) {
        Ok(Told::At(seconds)) => on_seconds(seconds),
        Ok(Told::Tracked(frames)) => tracked = frames,
        Ok(Told::People(found)) => has_people = found,
        Ok(Told::Failed(told)) => why = Some(told),
        Err(_) => {}
    };
    let mut partial = Vec::new();
    let mut read = |bytes: &[u8]| {
        partial.extend_from_slice(bytes);
        while let Some(end) = partial.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = partial.drain(..=end).collect();
            hear(&String::from_utf8_lossy(&line));
        }
    };
    let ended = follow(command, reins, &mut read, &mut |_| {});
    let ended = ended.map_err(|error| match MediaError::from(error) {
        MediaError::Cancelled => NoCopy::Cancelled,
        MediaError::Stalled(_) => failed("Apple's Vision took far too long with this footage."),
        error => failed(&error.to_string()),
    })?;
    if ended.code != 0 {
        tracing::warn!("vision ended with {}: {}", ended.code, ended.messages);
        let why = why.unwrap_or_else(|| "Apple's Vision stopped with an error of its own".into());
        return Err(failed(&format!(
            "This footage couldn't be looked at: {why}."
        )));
    }
    let frames = tracked.into_iter().map(|(seconds, area)| TrackedFrame {
        seconds,
        area: area.map(area_of),
    });
    Ok(Found {
        tracked: frames.collect(),
        has_people,
    })
}

fn failed(why: &str) -> NoCopy {
    NoCopy::Failed(why.to_owned())
}

pub(super) const ARGUMENT: &str = "vision-worker";

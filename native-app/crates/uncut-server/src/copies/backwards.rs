//! The backwards copies that the reversed clips of a project read.

use std::path::Path;
use std::sync::Arc;

use uncut_core::Timeline;
use uncut_core::source::{media_of, reversed_range};
use uncut_media::{BackwardsCopy, BackwardsSource, CopyFileState, copies_in, file_key};
use uncut_model::{Media, Project};
use uncut_protocol::{ProxyPhase, ProxyState, ReversedPart};

use super::runs::Runs;
use super::table::{Copy, Needed, Turn};

impl Copy for BackwardsCopy {
    const TURN: Turn = Turn::Backwards;

    fn is(&self, other: &Self) -> bool {
        self == other
    }

    fn describe(&self) -> ProxyState {
        ProxyState {
            media_id: self.media_id.clone(),
            phase: ProxyPhase::Queued,
            key: Some(self.key.clone()),
            progress: None,
            waiting: None,
            error: None,
            reverse: Some(ReversedPart {
                from: self.from as f64,
                to: self.to as f64,
            }),
            vision: None,
        }
    }
}

/// The copies a project reads, those of its nested sequences too. None for footage that is missing.
pub(super) fn copies_of(folder: &Path, project: &Arc<Project>) -> Vec<BackwardsCopy> {
    let timeline = Timeline::new(project);
    let project = timeline.project();
    let mut copies: Vec<BackwardsCopy> = Vec::new();
    for track in &project.tracks {
        for (index, item) in track.items.iter().enumerate() {
            let range = reversed_range(project, track, index);
            let Some((range, media)) = range.zip(media_of(project, item)) else {
                continue;
            };
            let path = folder.join(&media.path);
            let Ok(key) = file_key(&path) else {
                continue;
            };
            let copy = BackwardsCopy {
                project: folder.to_path_buf(),
                media_id: media.id.clone(),
                path,
                key,
                from: range.from as u64,
                to: range.to as u64,
                fps: project.canvas.fps,
                source: source_of(media),
            };
            if !copies.contains(&copy) {
                copies.push(copy);
            }
        }
    }
    copies
}

fn source_of(media: &Media) -> BackwardsSource {
    let Some(probe) = &media.probe else {
        return BackwardsSource::default();
    };
    let size = probe.width.zip(probe.height);
    BackwardsSource {
        size: size.map(|(width, height)| (width as u32, height as u32)),
        fps: probe.fps,
        has_sound: probe.has_audio == Some(true),
    }
}

pub(super) fn needed(folder: &Path, project: &Arc<Project>) -> Vec<Needed<BackwardsCopy>> {
    let copies = copies_of(folder, project).into_iter();
    let needed = copies.map(|copy| Needed {
        is_there: copy.find().is_some(),
        copy,
    });
    needed.collect()
}

/// Removes what no clip reads any more, and what nobody finished.
pub(super) fn sweep(project: &Path, needed: &[Needed<BackwardsCopy>], runs: &Runs) {
    let folder = BackwardsCopy::folder(project);
    for file in copies_in(project, &folder) {
        let is_needed = || {
            let mut needed = needed.iter();
            needed.any(|needed| needed.copy.name() == file.name)
        };
        match file.state {
            CopyFileState::BeingMade => {}
            CopyFileState::Finished if is_needed() => {}
            CopyFileState::Finished | CopyFileState::Abandoned => {
                runs.remove_unused(&folder, &file);
            }
        }
    }
}

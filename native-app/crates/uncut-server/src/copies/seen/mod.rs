//! What Vision sees in the footage: mattes and faces for the effects that need them, made in the
//! background, and what somebody asked to be looked for right now.

mod ask;
mod order;
#[cfg(target_os = "macos")]
mod worker;

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use uncut_analysis::vision::{SeenFiles, face_steps, owner_of, read_faces};
use uncut_core::Timeline;
use uncut_core::source::known_length;
use uncut_core::vision::{Need, STEP_SECONDS, looked_at};
use uncut_media::tools::{Hold, Reins, Tools};
use uncut_media::{Cancel, CopyFileState, copies_in, file_key};
use uncut_model::{Media, Project};
use uncut_protocol::{FoundFace, ProxyPhase, ProxyState, VisionMode, VisionOutput, VisionPart};

pub(super) use self::ask::Asked;
pub(crate) use self::ask::Asking;
use self::order::{Order, Task, follow_order};
#[cfg(target_os = "macos")]
pub(crate) use self::worker::run_as_vision_worker;
use super::runs::NoCopy;
use super::table::{Copy, Needed, Turn};

pub(crate) const NEEDS_A_MAC: &str =
    "Finding people, faces and objects in footage needs a Mac: it uses Apple's Vision.";

/// One kind of thing to see in one media, in these steps of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Sight {
    files: SeenFiles,
    path: PathBuf,
    needs: Need,
    steps: Vec<Range<u32>>,
}

/// The faces that were found, by the files they are kept in.
#[derive(Default)]
pub(super) struct FaceLists(Mutex<HashMap<PathBuf, Vec<FoundFace>>>);

impl FaceLists {
    /// None for what holds no faces, or nobody has looked at.
    fn of(&self, sight: &Sight) -> Option<Vec<FoundFace>> {
        let steps = sight.steps.first().filter(|_| !sight.is_matte())?;
        let mut known = sight.files.known_faces().into_iter();
        let (_, place) = known.find(|(all, _)| covers(all, steps))?;
        let mut lists = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(list) = lists.get(&place) {
            return Some(list.clone());
        }
        let found = read_faces(&place)?
            .list()
            .into_iter()
            .map(|face| FoundFace {
                id: face.id,
                from: face.from,
                to: face.to,
            });
        let found: Vec<_> = found.collect();
        lists.insert(place, found.clone());
        Some(found)
    }

    pub fn add_to(&self, sight: &Sight, state: &mut ProxyState) {
        if let Some(part) = state
            .vision
            .as_mut()
            .filter(|_| state.phase == ProxyPhase::Done)
        {
            part.faces = self.of(sight);
        }
    }
}

fn covers(all: &Range<u32>, steps: &Range<u32>) -> bool {
    all.start <= steps.start && steps.end <= all.end
}

impl Copy for Sight {
    const TURN: Turn = Turn::Vision;

    fn is(&self, other: &Self) -> bool {
        self == other
    }

    fn describe(&self) -> ProxyState {
        let seconds = |step: Option<u32>| f64::from(step.unwrap_or_default()) * STEP_SECONDS;
        let (output, mode) = match self.needs {
            Need::Person => (VisionOutput::Matte, Some(VisionMode::Person)),
            Need::Subject => (VisionOutput::Matte, Some(VisionMode::Subject)),
            Need::Faces => (VisionOutput::Faces, None),
        };
        let part = VisionPart {
            output,
            mode,
            start: seconds(self.steps.first().map(|steps| steps.start)),
            end: seconds(self.steps.last().map(|steps| steps.end)),
            item: None,
            target: None,
            faces: None,
        };
        state_of(&self.files, part)
    }
}

fn state_of(files: &SeenFiles, part: VisionPart) -> ProxyState {
    ProxyState {
        media_id: files.media.clone(),
        phase: ProxyPhase::Queued,
        key: Some(files.key.clone()),
        progress: None,
        waiting: None,
        error: None,
        reverse: None,
        vision: Some(part),
    }
}

/// How the process that looks is started. Without a program there is no Vision here.
pub(super) struct Looker<'a> {
    pub tools: &'a Tools,
    pub program: Option<&'a Path>,
}

impl Sight {
    pub fn is_matte(&self) -> bool {
        self.needs != Need::Faces
    }

    fn missing(&self) -> Vec<Range<u32>> {
        if self.is_matte() {
            return self.files.missing_mattes(self.needs, &self.steps);
        }
        let known = self.files.known_faces();
        let is_known = |steps: &Range<u32>| {
            let mut known = known.iter();
            known.any(|(all, _)| covers(all, steps))
        };
        let steps = self.steps.iter().cloned();
        steps.filter(|steps| !is_known(steps)).collect()
    }

    pub fn make(
        &self,
        looker: &Looker,
        cancel: &Cancel,
        hold: &Hold,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<(), NoCopy> {
        let missing = self.missing();
        let seconds_of = |steps: &Range<u32>| f64::from(steps.end - steps.start) * STEP_SECONDS;
        let all: f64 = missing.iter().map(seconds_of).sum();
        let mut done = 0.0;
        for steps in missing {
            let (begin, length) = (f64::from(steps.start) * STEP_SECONDS, seconds_of(&steps));
            let task = match self.needs {
                Need::Faces => Task::Faces { steps },
                needs => Task::mattes(needs, steps),
            };
            let order = Order::new(&self.files, &self.path, task);
            let mut on_seconds = |at: f64| {
                on_progress((done + (at - begin).clamp(0.0, length)) / all);
            };
            follow_order(
                looker,
                &order,
                &reins(cancel, hold, length),
                &mut on_seconds,
            )?;
            done += length;
        }
        Ok(())
    }
}

/// Far longer than looking at so many seconds takes.
fn reins(cancel: &Cancel, hold: &Hold, seconds: f64) -> Reins {
    Reins {
        cancel: cancel.clone(),
        hold: hold.clone(),
        limit: Duration::from_secs(300) + Duration::from_secs_f64(seconds.clamp(0.0, 1e6) * 60.0),
    }
}

/// None for footage that is missing.
fn files_of(folder: &Path, media: &Media) -> Option<(SeenFiles, PathBuf)> {
    let path = folder.join(&media.path);
    let files = SeenFiles {
        project: folder.to_path_buf(),
        media: media.id.clone(),
        key: file_key(&path).ok()?,
    };
    Some((files, path))
}

/// What the effects of a project need seen, those of its nested sequences too.
pub(super) fn needed(folder: &Path, project: &Arc<Project>) -> Vec<Needed<Sight>> {
    let timeline = Timeline::new(project);
    let project = timeline.project();
    let mut sights: Vec<Sight> = Vec::new();
    for looked in looked_at(project) {
        let media = project.media.iter().find(|media| media.id == looked.media);
        let Some(media) = media else {
            continue;
        };
        let steps = match looked.needs {
            Need::Faces => face_steps(&looked.steps, steps_in(project, media)),
            _ => looked.steps,
        };
        let alike = sights.iter_mut().find(|sight| {
            sight.files.media == looked.media
                && sight.needs == looked.needs
                && (sight.is_matte() || sight.steps[0] == steps)
        });
        if let Some(sight) = alike {
            sight.steps.push(steps);
            continue;
        }
        let Some((files, path)) = files_of(folder, media) else {
            continue;
        };
        sights.push(Sight {
            files,
            path,
            needs: looked.needs,
            steps: vec![steps],
        });
    }
    let needed = sights.into_iter().map(|mut sight| {
        sight.steps = merged(std::mem::take(&mut sight.steps));
        Needed {
            is_there: sight.missing().is_empty(),
            copy: sight,
        }
    });
    needed.collect()
}

fn steps_in(project: &Project, media: &Media) -> u32 {
    let seconds = known_length(media).unwrap_or_default() / project.canvas.fps;
    (seconds / STEP_SECONDS).ceil().max(1.0) as u32
}

fn merged(mut steps: Vec<Range<u32>>) -> Vec<Range<u32>> {
    steps.sort_by_key(|steps| steps.start);
    let mut merged: Vec<Range<u32>> = Vec::with_capacity(steps.len());
    for steps in steps {
        match merged.last_mut() {
            Some(last) if steps.start <= last.end => last.end = last.end.max(steps.end),
            _ => merged.push(steps),
        }
    }
    merged
}

/// Removes what nobody finished, and what was seen in older versions of the project's media.
pub(super) fn sweep(folder: &Path, project: &Project) {
    let is_old = |name: &str| {
        let Some((media, key)) = owner_of(name) else {
            return false;
        };
        let listed = project.media.iter().find(|listed| listed.id == media);
        let now = listed.and_then(|media| file_key(&folder.join(&media.path)).ok());
        now.is_some_and(|now| now != key)
    };
    for file in copies_in(folder, &SeenFiles::folder(folder)) {
        match file.state {
            CopyFileState::BeingMade => {}
            CopyFileState::Finished if !is_old(&file.name) => {}
            CopyFileState::Finished | CopyFileState::Abandoned => super::remove(&file),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_of_one_media_are_looked_at_once() {
        assert_eq!(merged(vec![5..6, 0..2, 1..3, 3..4]), [0..4, 5..6]);
    }
}

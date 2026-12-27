//! Looking at footage for somebody who waits for the answer.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use uncut_analysis::vision::{SeenFiles, read_leads};
use uncut_core::plan::{Sighted, ToSee};
use uncut_core::vision::STEP_SECONDS;
use uncut_media::Cancel;
use uncut_model::{Id, Project};
use uncut_protocol::{ProxyPhase, ProxyState, VisionOutput, VisionPart};

use super::order::{Order, Task, follow_order};
use super::{files_of, reins, state_of};
use crate::copies::Copies;
use crate::copies::runs::NoCopy;

static ASKED: AtomicU64 = AtomicU64::new(0);

/// Who asks, and what for.
#[derive(Clone, Debug)]
pub(crate) struct Asking {
    pub folder: PathBuf,
    pub project: Arc<Project>,
    pub to_see: ToSee,
    /// The item that is changed after it, and the clip it follows something in.
    pub item: Option<Id>,
    pub target: Option<Id>,
}

/// Something that is looked for right now.
pub(in crate::copies) struct Asked {
    id: u64,
    cancel: Cancel,
    pub state: ProxyState,
}

impl Copies {
    /// Blocks until it was seen. It waits while something plays or is exported.
    pub fn see(&self, asking: &Asking, cancel: &Cancel) -> Result<Sighted, NoCopy> {
        let (ToSee::Lead { media, .. } | ToSee::Object { media, .. } | ToSee::People { media, .. }) =
            &asking.to_see;
        let media = asking
            .project
            .media
            .iter()
            .find(|listed| listed.id == *media);
        let found = media.and_then(|media| files_of(&asking.folder, media));
        let gone = || NoCopy::Failed("The file of that clip is missing.".into());
        let (files, path) = found.ok_or_else(gone)?;

        let (task, output, start, end) = match &asking.to_see {
            ToSee::Lead { steps, .. } => {
                if let Some(leads) = read_leads(&files.leads(steps)) {
                    return Ok(Sighted::Lead(leads));
                }
                let seconds = |step: u32| f64::from(step) * STEP_SECONDS;
                let steps = steps.clone();
                let (start, end) = (seconds(steps.start), seconds(steps.end));
                (Task::Lead { steps }, VisionOutput::Lead, start, end)
            }
            ToSee::Object { mark, .. } => {
                (Task::track(mark), VisionOutput::Track, mark.start, mark.end)
            }
            ToSee::People { seconds, .. } => {
                let start = seconds.iter().copied().fold(f64::MAX, f64::min);
                let end = seconds.iter().copied().fold(0.0, f64::max);
                let seconds = seconds.clone();
                let task = Task::People { seconds };
                (task, VisionOutput::People, start.min(end), end)
            }
        };
        let part = VisionPart {
            output,
            mode: None,
            start,
            end,
            item: asking.item.clone(),
            target: asking.target.clone(),
            faces: None,
        };
        let order = Order::new(&files, &path, task);
        let seen = self.told_of(&files, part, cancel, |on_progress| {
            let mut on_seconds = |at: f64| on_progress((at - start) / (end - start).max(1e-6));
            let reins = reins(cancel, &self.vision_waits, end - start);
            follow_order(&self.looker(), &order, &reins, &mut on_seconds)
        })?;
        match &asking.to_see {
            ToSee::Lead { steps, .. } => {
                let leads = read_leads(&files.leads(steps));
                let lost =
                    || NoCopy::Failed("What was found in this clip couldn't be read.".into());
                leads.map(Sighted::Lead).ok_or_else(lost)
            }
            ToSee::Object { mark, .. } => Ok(Sighted::Object(mark.start, seen.tracked)),
            ToSee::People { .. } => Ok(Sighted::People(seen.has_people)),
        }
    }

    /// Clients see how far it is for as long as `work` runs.
    fn told_of<T>(
        &self,
        files: &SeenFiles,
        part: VisionPart,
        cancel: &Cancel,
        work: impl FnOnce(&mut dyn FnMut(f64)) -> Result<T, NoCopy>,
    ) -> Result<T, NoCopy> {
        let id = ASKED.fetch_add(1, Ordering::Relaxed);
        let mut state = state_of(files, part);
        (state.phase, state.progress) = (ProxyPhase::Running, Some(0.0));
        let asked = Asked {
            id,
            cancel: cancel.clone(),
            state,
        };
        self.change(|table| table.asked.push(asked));
        let mut last = 0.0;
        let made = work(&mut |share: f64| {
            if share - last < 0.01 {
                return;
            }
            last = share;
            self.change(|table| {
                let asked = table.asked.iter_mut().find(|asked| asked.id == id);
                if let Some(asked) = asked {
                    asked.state.progress = Some(share.clamp(0.0, 1.0));
                }
            });
        });
        self.change(|table| table.asked.retain(|asked| asked.id != id));
        made
    }

    /// Stops what is looked for to change this item.
    pub fn stop_seeing_for(&self, item: &str) {
        let table = self.table();
        let asked = table.asked.iter().filter(|asked| {
            let part = asked.state.vision.as_ref();
            part.and_then(|part| part.item.as_deref()) == Some(item)
        });
        asked.for_each(Asked::stop);
    }
}

impl Asked {
    pub fn stop(&self) {
        self.cancel.cancel();
    }
}

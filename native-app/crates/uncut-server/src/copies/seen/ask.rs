//! Looking at footage for somebody who waits for the answer.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use uncut_analysis::vision::{SeenFiles, read_leads};
use uncut_core::plan::{ShotStarts, Sighted, ToSee};
use uncut_core::vision::STEP_SECONDS;
use uncut_media::Cancel;
use uncut_model::{Id, Media, Project};
use uncut_protocol::{ProxyPhase, ProxyState, VisionOutput, VisionPart};

use super::order::{Found, Order, Task, follow_order};
use super::shots::Shots;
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

impl Asking {
    pub(super) fn part(&self, output: VisionOutput, start: f64, end: f64) -> VisionPart {
        VisionPart {
            output,
            mode: None,
            start,
            end,
            item: self.item.clone(),
            target: self.target.clone(),
            faces: None,
        }
    }
}

/// A video that somebody asks about.
struct Footage<'a> {
    media: &'a Media,
    files: SeenFiles,
    path: PathBuf,
}

impl<'a> Footage<'a> {
    fn of(asking: &'a Asking, media: &str) -> Result<Self, NoCopy> {
        let mut listed = asking.project.media.iter();
        let media = listed.find(|listed| listed.id == media);
        let found = media.and_then(|media| Some((media, files_of(&asking.folder, media)?)));
        let gone = || NoCopy::Failed("The file of that clip is missing.".into());
        let (media, (files, path)) = found.ok_or_else(gone)?;
        Ok(Self { media, files, path })
    }
}

/// A video whose shots can't be found counts as one.
pub(super) fn one_shot(media: &str, problem: NoCopy) -> Result<ShotStarts, NoCopy> {
    match problem {
        NoCopy::Cancelled => Err(NoCopy::Cancelled),
        NoCopy::Failed(why) => {
            tracing::warn!("no shots were found in {media}: {why}");
            Ok(ShotStarts::new())
        }
    }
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
        let (media, task, output, start, end) = match &asking.to_see {
            ToSee::Shots(videos) => return self.see_shots(asking, videos, cancel),
            ToSee::Sounds(recordings) => return self.hear(asking, recordings, cancel),
            ToSee::Lead { media, steps } => return self.see_lead(asking, media, steps, cancel),
            ToSee::Object { media, mark } => {
                let task = Task::track(mark);
                (media, task, VisionOutput::Track, mark.start, mark.end)
            }
            ToSee::People { media, seconds } => {
                let start = seconds.iter().copied().fold(f64::MAX, f64::min);
                let end = seconds.iter().copied().fold(0.0, f64::max);
                let seconds = seconds.clone();
                let task = Task::People { seconds };
                (media, task, VisionOutput::People, start.min(end), end)
            }
        };
        let footage = Footage::of(asking, media)?;
        let part = asking.part(output, start, end);
        let seen = self.told_of(&footage.files, part, cancel, |on_progress| {
            self.look_at(&footage, task, start..end, cancel, on_progress)
        })?;
        Ok(match &asking.to_see {
            ToSee::Object { mark, .. } => Sighted::Object(mark.start, seen.tracked),
            _ => Sighted::People(seen.has_people),
        })
    }

    fn see_lead(
        &self,
        asking: &Asking,
        media: &str,
        steps: &Range<u32>,
        cancel: &Cancel,
    ) -> Result<Sighted, NoCopy> {
        let footage = Footage::of(asking, media)?;
        let shots = Shots::new(&asking.folder, &asking.project, footage.media, steps);
        let place = footage.files.leads(steps);
        let (leads, starts) = (read_leads(&place), self.known_shots(&shots));
        if let (Some(leads), Some(starts)) = (leads.clone(), starts.clone()) {
            return Ok(Sighted::Lead { leads, starts });
        }
        let seconds = |step: u32| f64::from(step) * STEP_SECONDS;
        let part = seconds(steps.start)..seconds(steps.end);
        let shown = asking.part(VisionOutput::Lead, part.start, part.end);
        self.told_of(&footage.files, shown, cancel, |on_progress| {
            let shares = match (&leads, &starts) {
                (None, None) => (0.5, 0.5),
                (None, Some(_)) => (0.0, 1.0),
                _ => (1.0, 0.0),
            };
            let starts = match starts {
                Some(starts) => starts,
                None => self
                    .find_shots(&shots, cancel, &self.vision_waits, &mut |share| {
                        on_progress(share * shares.0);
                    })
                    .or_else(|problem| one_shot(media, problem))?,
            };
            if let Some(leads) = leads {
                return Ok(Sighted::Lead { leads, starts });
            }
            let task = Task::Lead {
                steps: steps.clone(),
            };
            let mut on_progress = |share: f64| on_progress(shares.0 + share * shares.1);
            self.look_at(&footage, task, part, cancel, &mut on_progress)?;
            let lost = || NoCopy::Failed("What was found in this clip couldn't be read.".into());
            let leads = read_leads(&place).ok_or_else(lost)?;
            Ok(Sighted::Lead { leads, starts })
        })
    }

    fn see_shots(
        &self,
        asking: &Asking,
        videos: &[(Id, Range<u32>)],
        cancel: &Cancel,
    ) -> Result<Sighted, NoCopy> {
        let mut found = HashMap::new();
        for (media, steps) in videos {
            let footage = Footage::of(asking, media)?;
            let shots = Shots::new(&asking.folder, &asking.project, footage.media, steps);
            let starts = match self.known_shots(&shots) {
                Some(starts) => starts,
                None => {
                    let part = asking.part(VisionOutput::Shots, 0.0, shots.length());
                    self.told_of(&footage.files, part, cancel, |on_progress| {
                        self.find_shots(&shots, cancel, &self.vision_waits, on_progress)
                    })?
                }
            };
            found.insert(media.clone(), starts);
        }
        Ok(Sighted::Shots(found))
    }

    /// Has the worker look at a part of the footage, in seconds.
    fn look_at(
        &self,
        footage: &Footage,
        task: Task,
        part: Range<f64>,
        cancel: &Cancel,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Found, NoCopy> {
        let length = part.end - part.start;
        let mut on_seconds = |at: f64| on_progress((at - part.start) / length.max(1e-6));
        let order = Order::new(&footage.files, &footage.path, task);
        let reins = reins(cancel, &self.vision_waits, length);
        follow_order(&self.looker(), &order, &reins, &mut on_seconds)
    }

    /// Clients see how far it is for as long as `work` runs.
    pub(super) fn told_of<T>(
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

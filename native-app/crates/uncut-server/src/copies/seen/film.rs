//! Looking for people in all shots of a film that just got another shape.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use uncut_analysis::vision::{SeenFiles, read_faces, read_people};
use uncut_core::people::{SeenInMedia, Watched};
use uncut_core::plan::{PeopleFootage, ShotStarts};
use uncut_core::vision::{Faces, STEP_SECONDS, Sight};
use uncut_media::Cancel;
use uncut_model::{Id, Project};
use uncut_protocol::{ProxyPhase, ProxyState, ProxyWait, VisionOutput, VisionPart};

use super::ask::one_shot;
use super::order::{Order, Task, follow_order};
use super::shots::Shots;
use super::{covers, files_of, reins};
use crate::copies::runs::NoCopy;
use crate::copies::{Copies, Table};

/// What was found is kept after each so many steps, so that little is lost when it is stopped.
const CHUNK: usize = 60;
/// Known faces are read this often, in seconds, as people are looked for.
const EVERY: f64 = 0.25;
const WAITS: Duration = Duration::from_millis(100);

#[derive(Clone, Debug)]
pub(crate) struct FilmAsking {
    pub folder: PathBuf,
    pub project: Arc<Project>,
    pub footage: PeopleFootage,
}

/// How far it is in the open film, or why it ended.
pub(in crate::copies) struct FilmLook {
    folder: PathBuf,
    cancel: Cancel,
    state: ProxyState,
}

impl FilmLook {
    fn new(asking: &FilmAsking, cancel: &Cancel, seconds: f64) -> Self {
        let first = asking.footage.first().map(|(media, _)| media.clone());
        let part = VisionPart {
            output: VisionOutput::Film,
            mode: None,
            start: 0.0,
            end: seconds,
            item: None,
            target: None,
            faces: None,
        };
        let state = ProxyState {
            media_id: first.unwrap_or_default(),
            phase: ProxyPhase::Running,
            key: None,
            progress: Some(0.0),
            waiting: None,
            error: None,
            reverse: None,
            vision: Some(part),
        };
        Self {
            folder: asking.folder.clone(),
            cancel: cancel.clone(),
            state,
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn stop(&self) {
        self.cancel.cancel();
    }

    pub fn state(&self, table: &Table) -> ProxyState {
        let mut state = self.state.clone();
        if state.phase == ProxyPhase::Running && table.is_exporting {
            (state.phase, state.waiting) = (ProxyPhase::Queued, Some(ProxyWait::Export));
        }
        state
    }
}

/// How much of the work is done, from 0 to 1.
#[derive(Default)]
struct Shares {
    people: f64,
    shots: f64,
    told: f64,
}

impl Shares {
    /// All of it, when it is worth telling.
    fn news(&mut self) -> Option<f64> {
        let share = f64::midpoint(self.people, self.shots);
        let is_new = share - self.told >= 0.01;
        is_new.then(|| {
            self.told = share;
            share
        })
    }
}

/// One of the videos, and what of it nobody has looked at yet.
struct Video {
    media: Id,
    files: SeenFiles,
    path: PathBuf,
    steps: Vec<Range<u32>>,
    missing: Vec<Range<u32>>,
    shots: Shots,
}

impl Copies {
    /// Blocks until the whole film was looked through, and the shots of its videos are found. It
    /// goes on for as long as `is_wanted`.
    pub fn see_film(
        &self,
        asking: &FilmAsking,
        cancel: &Cancel,
        is_wanted: &dyn Fn() -> bool,
    ) -> Result<SeenInMedia, NoCopy> {
        let _alone = self.films.lock().unwrap_or_else(PoisonError::into_inner);
        let videos = videos_of(asking);
        let missing = videos.iter().flat_map(|video| &video.missing);
        let seconds: f64 = missing.map(seconds_of).sum();
        let is_shown = self.shown.folder().as_ref() == Some(&asking.folder);
        if is_shown {
            let look = FilmLook::new(asking, cancel, seconds);
            self.change(|table| table.film = Some(look));
        }
        let shares = Mutex::new(Shares::default());
        let tell = |change: &dyn Fn(&mut Shares)| {
            let mut shares = shares.lock().unwrap_or_else(PoisonError::into_inner);
            change(&mut shares);
            if let Some(share) = shares.news().filter(|_| is_shown) {
                self.tell_film(cancel, |state| state.progress = Some(share));
            }
        };
        let seen = thread::scope(|scope| {
            let finding = scope
                .spawn(|| self.shots_in(&videos, cancel, &|share| tell(&|all| all.shots = share)));
            let mut on_done = |done: f64| {
                let share = (done / seconds.max(1e-6)).min(1.0);
                tell(&|all| all.people = share);
            };
            let looked = self.look_through(&videos, cancel, is_wanted, &mut on_done);
            if looked.is_err() {
                cancel.cancel();
            }
            tell(&|all| all.people = 1.0);
            while !finding.is_finished() {
                if !is_wanted() {
                    cancel.cancel();
                }
                thread::sleep(WAITS);
            }
            let shots = finding.join().unwrap_or(Err(NoCopy::Cancelled));
            looked.and(shots)
        });
        if is_shown {
            self.end_film(cancel, seen.as_ref().err());
        }
        let watched = |(video, starts): (&Video, ShotStarts)| {
            let sights = video.sights();
            (video.media.clone(), Watched { sights, starts })
        };
        seen.map(|starts| videos.iter().zip(starts).map(watched).collect())
    }

    /// Of each video, in their order.
    fn shots_in(
        &self,
        videos: &[Video],
        cancel: &Cancel,
        on_share: &dyn Fn(f64),
    ) -> Result<Vec<ShotStarts>, NoCopy> {
        let count = videos.len() as f64;
        let mut all = Vec::with_capacity(videos.len());
        for (index, video) in videos.iter().enumerate() {
            let mut on_progress = |share: f64| on_share((index as f64 + share) / count);
            let starts = self.find_shots(&video.shots, cancel, &self.film_waits, &mut on_progress);
            all.push(starts.or_else(|problem| one_shot(&video.media, problem))?);
        }
        on_share(1.0);
        Ok(all)
    }

    fn look_through(
        &self,
        videos: &[Video],
        cancel: &Cancel,
        is_wanted: &dyn Fn() -> bool,
        on_done: &mut dyn FnMut(f64),
    ) -> Result<(), NoCopy> {
        let (mut done, mut found, mut last_problem) = (0.0, 0, None);
        for video in videos {
            let mut problem = None;
            for steps in &video.missing {
                let length = seconds_of(steps);
                if problem.is_none() {
                    if cancel.is_cancelled() || !is_wanted() {
                        return Err(NoCopy::Cancelled);
                    }
                    let begin = f64::from(steps.start) * STEP_SECONDS;
                    let mut on_seconds = |at: f64| {
                        on_done(done + (at - begin).clamp(0.0, length));
                        if !is_wanted() {
                            cancel.cancel();
                        }
                    };
                    let task = Task::Everybody {
                        steps: steps.clone(),
                    };
                    let order = Order::new(&video.files, &video.path, task);
                    let reins = reins(cancel, &self.film_waits, length);
                    match follow_order(&self.looker(), &order, &reins, &mut on_seconds) {
                        Ok(_) => {}
                        Err(NoCopy::Cancelled) => return Err(NoCopy::Cancelled),
                        Err(NoCopy::Failed(why)) => problem = Some(why),
                    }
                }
                done += length;
                on_done(done);
            }
            match problem {
                None => found += 1,
                Some(why) => {
                    tracing::warn!("no people were looked for in {}: {why}", video.media);
                    last_problem = Some(why);
                }
            }
        }
        match last_problem {
            Some(why) if found == 0 => Err(NoCopy::Failed(why)),
            _ => Ok(()),
        }
    }

    fn tell_film(&self, cancel: &Cancel, change: impl FnOnce(&mut ProxyState)) {
        self.change(|table| {
            let film = table.film.as_mut();
            if let Some(film) = film.filter(|film| film.cancel.is(cancel)) {
                change(&mut film.state);
            }
        });
    }

    /// Why it failed stays to be read until somebody closes it.
    fn end_film(&self, cancel: &Cancel, problem: Option<&NoCopy>) {
        if let Some(NoCopy::Failed(why)) = problem {
            return self.tell_film(cancel, |state| {
                state.phase = ProxyPhase::Failed;
                state.error = Some(why.clone());
            });
        }
        self.change(|table| {
            table.film.take_if(|film| film.cancel.is(cancel));
        });
    }

    /// The open film got another shape, so what was looked for before isn't wanted any more.
    pub fn begin_film(&self) -> Cancel {
        self.stop_film();
        let cancel = Cancel::default();
        self.table().film_asked = cancel.clone();
        cancel
    }

    /// Stops looking through the open film, or closes what it ended with.
    pub fn stop_film(&self) {
        self.change(|table| {
            table.film_asked.cancel();
            if let Some(film) = table.film.take() {
                film.stop();
            }
        });
    }

    /// What was found couldn't be used.
    pub fn fail_film(&self, asking: &FilmAsking, cancel: &Cancel, why: String) {
        let mut look = FilmLook::new(asking, cancel, 0.0);
        look.state.phase = ProxyPhase::Failed;
        look.state.error = Some(why);
        self.change(|table| table.film = Some(look));
    }
}

fn seconds_of(steps: &Range<u32>) -> f64 {
    f64::from(steps.end - steps.start) * STEP_SECONDS
}

/// Those whose files are there.
fn videos_of(asking: &FilmAsking) -> Vec<Video> {
    let listed = &asking.project.media;
    let videos = asking.footage.iter().filter_map(|(media, steps)| {
        let listed = listed.iter().find(|listed| listed.id == *media)?;
        let (files, path) = files_of(&asking.folder, listed)?;
        let from = steps.iter().map(|steps| steps.start).min()?;
        let to = steps.iter().map(|steps| steps.end).max()?;
        Some(Video {
            missing: missing_in(&files, steps),
            shots: Shots::new(&asking.folder, &asking.project, listed, &(from..to)),
            media: media.clone(),
            files,
            path,
            steps: steps.clone(),
        })
    });
    videos.collect()
}

fn missing_in(files: &SeenFiles, steps: &[Range<u32>]) -> Vec<Range<u32>> {
    let known: Vec<Range<u32>> = files.known_people().into_iter().map(|(it, _)| it).collect();
    let is_known = |step: &u32| known.iter().any(|known| known.contains(step));
    let mut missing = Vec::new();
    for steps in steps {
        if faces_of(files, steps).is_some() {
            continue;
        }
        let unknown: Vec<u32> = steps.clone().filter(|step| !is_known(step)).collect();
        let stretches = unknown.chunk_by(|one, next| one + 1 == *next);
        let chunks = stretches.flat_map(|stretch| stretch.chunks(CHUNK));
        missing.extend(chunks.map(|chunk| chunk[0]..chunk[chunk.len() - 1] + 1));
    }
    missing
}

/// The faces that an effect had looked for in all of these steps, if there are any.
fn faces_of(files: &SeenFiles, steps: &Range<u32>) -> Option<Faces> {
    let mut known = files.known_faces().into_iter();
    let (_, place) = known.find(|(all, _)| covers(all, steps))?;
    read_faces(&place).filter(|faces| !faces.faces.is_empty())
}

impl Video {
    fn sights(&self) -> Vec<Sight> {
        let known = self.files.known_people();
        let mut sights: Vec<Sight> = Vec::new();
        for steps in &self.steps {
            if let Some(faces) = faces_of(&self.files, steps) {
                sights.extend(sights_of(&faces, steps));
                continue;
            }
            let own = known.iter().filter(|(all, _)| overlap(all, steps));
            sights.extend(own.filter_map(|(_, place)| read_people(place)).flatten());
        }
        sights.sort_by(|one, other| one.seconds.total_cmp(&other.seconds));
        sights.dedup_by(|one, other| one.seconds == other.seconds);
        sights
    }
}

fn overlap(one: &Range<u32>, other: &Range<u32>) -> bool {
    one.start < other.end && other.start < one.end
}

fn sights_of(faces: &Faces, steps: &Range<u32>) -> Vec<Sight> {
    let begin = f64::from(steps.start) * STEP_SECONDS;
    let looks = (seconds_of(steps) / EVERY) as u32;
    let seconds = (0..looks).map(|look| begin + f64::from(look) * EVERY);
    let sight = |seconds| Sight {
        seconds,
        faces: faces
            .at(seconds)
            .into_iter()
            .map(|(_, face)| face)
            .collect(),
        ..Sight::default()
    };
    seconds.filter(|at| faces.covers(*at)).map(sight).collect()
}

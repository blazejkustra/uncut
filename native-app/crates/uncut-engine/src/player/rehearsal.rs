//! The thread that runs the scripts of the graphics ahead of the playhead, and decodes the media
//! inside drawings. It may wait for files and decoders, and a script may take its time here.

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use uncut_media::trouble;
use uncut_media::{Cancel, Decoders};
use uncut_model::{Id, Project};
use uncut_render::{FrameSet, LayerId, Slot};
use uncut_scene::{Fonts, PictureRef};
use uncut_script::Patience;

use super::drawings::{Failure, Kept, News, Outcome, Scenery, whole_frame};
use super::link::{Link, Scene};
use crate::files::Files;
use crate::graphics::{Cue, Insert, Inserts, Performer, Trouble, is_graphic};
use crate::{EngineError, MediaLibrary};

/// Frames that are drawn ahead at the usual speed, and at the most.
const AHEAD: f64 = 8.0;
const MOST_AHEAD: f64 = 24.0;
/// How long before it shows a graphic is loaded, in seconds.
const LOAD_BEFORE: f64 = 2.0;
/// How often the files are looked at while nothing moves.
const LOOK_AT_FILES: Duration = Duration::from_secs(1);
/// Frames of videos in graphics are decoded no larger, as in the TypeScript app.
const LARGEST: (u32, u32) = (1920, 1920);
const DECODE_LIMIT: Duration = Duration::from_secs(2);

/// What the thread works with.
pub struct RehearsalParts {
    pub library: Arc<dyn MediaLibrary>,
    pub files: Arc<Files>,
    pub decoders: Arc<dyn Decoders>,
    pub link: Arc<Link>,
}

/// The frame that shows. A newer one replaces those that wait.
pub struct Look {
    pub scene: Arc<Scene>,
    pub edition: u64,
    /// A whole one.
    pub frame: f64,
    pub rate: f64,
    pub stills: Vec<PictureRef>,
}

pub struct Rehearsal {
    library: Arc<dyn MediaLibrary>,
    link: Arc<Link>,
    looks: Receiver<Look>,
    tell: Sender<News>,
    performer: Option<(Arc<Fonts>, Performer)>,
    inserts: Inserts,
    edition: u64,
    /// What the render thread has, and whether it is large.
    told: Kept<bool>,
}

impl Rehearsal {
    pub fn start(
        parts: RehearsalParts,
        looks: Receiver<Look>,
        tell: Sender<News>,
    ) -> Result<(), EngineError> {
        let work = move || {
            let RehearsalParts {
                library,
                files,
                decoders,
                link,
            } = parts;
            let own = Arc::clone(&library);
            let inserts = Inserts::new(own, files, decoders, Some(LARGEST), DECODE_LIMIT);
            let rehearsal = Self {
                library,
                link,
                looks,
                tell,
                performer: None,
                inserts,
                edition: 0,
                told: Kept::new(),
            };
            rehearsal.run();
        };
        let started = thread::Builder::new()
            .name("uncut-graphics".into())
            .spawn(work);
        started.map(|_| ()).map_err(|error| {
            EngineError::Refused(format!(
                "The preview can't draw graphics: {}.",
                trouble::reason(&error)
            ))
        })
    }

    fn run(mut self) {
        let mut look = self.looks.recv().ok();
        while let Some(now) = look {
            self.follow(&now);
            look = self.next(now);
        }
    }

    /// The newest one, or the same again when a file of it changed. `None` when the player is gone.
    fn next(&mut self, look: Look) -> Option<Look> {
        loop {
            match self.looks.recv_timeout(LOOK_AT_FILES) {
                Ok(newer) => return Some(self.looks.try_iter().last().unwrap_or(newer)),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {
                    self.inserts.rest();
                    if self.forget_changed(&look) {
                        return Some(look);
                    }
                }
            }
        }
    }

    fn forget_changed(&mut self, look: &Look) -> bool {
        let Some((_, performer)) = &mut self.performer else {
            return false;
        };
        let mut has_changed = false;
        for cue in cues_at(look, look.frame) {
            if performer.close_if_changed(&cue.item) {
                self.told.forget(&cue.item.id);
                let _ = self.tell.send(News::Outdated(cue.item.id.clone()));
                has_changed = true;
            }
        }
        has_changed
    }

    fn follow(&mut self, look: &Look) {
        if self.edition != look.edition {
            self.edition = look.edition;
            self.told.clear();
        }
        let project = Arc::clone(look.scene.timeline.project());
        for picture in &look.stills {
            self.tell_still(&project, picture);
        }
        let mut made = [0; 2];
        for cue in cues_ahead(look) {
            if !self.looks.is_empty() {
                return;
            }
            let is_large = self.rehearse(look, &project, cue);
            let count = &mut made[usize::from(is_large)];
            *count += 1;
            // Any more would push out the first of them.
            if *count >= Kept::<bool>::most(is_large) * 3 / 4 {
                return;
            }
        }
    }

    /// Returns whether the drawing is a large one.
    fn rehearse(&mut self, look: &Look, project: &Arc<Project>, cue: Cue) -> bool {
        let local = whole_frame(&cue.item, cue.local);
        if let Some(is_large) = self.told.get(&cue.item.id, local) {
            return *is_large;
        }
        let item = cue.item.id.clone();
        let local_cue = Cue {
            local: local as f64,
            ..cue
        };
        let outcome = self.scenery(look, project, &local_cue);
        let is_large = outcome
            .as_ref()
            .is_ok_and(|scenery| !scenery.frames.0.is_empty());
        self.told.put(item.clone(), local, is_large, is_large);
        self.tell(News::Drawn {
            edition: self.edition,
            item,
            local,
            is_large,
            outcome,
        });
        is_large
    }

    fn scenery(&mut self, look: &Look, project: &Arc<Project>, cue: &Cue) -> Outcome {
        let performer = performer_with(&mut self.performer, &look.scene.fonts, &self.library);
        let lists = performer
            .draw(project, cue, None)
            .map_err(|trouble| failure_of(cue, &trouble))?;
        let wanted = Insert::of(&cue.item.id, &lists);
        let mut frames = FrameSet::default();
        self.inserts
            .fill(project, &wanted, &mut frames, &Cancel::default())
            .map_err(|error| Failure {
                message: error.to_string(),
                is_missing: false,
            })?;
        Ok(Arc::new(Scenery { lists, frames }))
    }

    fn tell_still(&mut self, project: &Project, picture: &PictureRef) {
        let layer = LayerId {
            item: Id::new(),
            slot: Slot::Node {
                sample: 0,
                picture: 0,
            },
        };
        let wanted = Insert {
            layer,
            picture: picture.clone(),
        };
        let mut frames = FrameSet::default();
        let filled = self
            .inserts
            .fill(project, &[wanted], &mut frames, &Cancel::default());
        let frame = filled.map_err(|error| error.error);
        let frame = frame.map(|()| frames.0.pop().map(|(_, frame)| frame));
        if let Some(frame) = frame.transpose() {
            self.tell(News::Still(picture.clone(), frame));
        }
    }

    fn tell(&self, news: News) {
        // The other thread ends together with the player.
        let _ = self.tell.send(news);
        self.link.wake();
    }
}

fn performer_with<'a>(
    known: &'a mut Option<(Arc<Fonts>, Performer)>,
    fonts: &Arc<Fonts>,
    library: &Arc<dyn MediaLibrary>,
) -> &'a mut Performer {
    let kept = known.take().filter(|(own, _)| Arc::ptr_eq(own, fonts));
    let (_, performer) = known.insert(kept.unwrap_or_else(|| {
        let library = Arc::clone(library);
        let performer = Performer::new(library, Arc::clone(fonts), Patience::Preview);
        (Arc::clone(fonts), performer)
    }));
    performer
}

/// The same words for every frame, so that a clip has one trouble and not one for each.
fn failure_of(cue: &Cue, trouble: &Trouble) -> Failure {
    let source = cue.item.src.as_deref().unwrap_or_default();
    Failure {
        message: format!("{source}: {trouble}"),
        is_missing: matches!(trouble, Trouble::Unreadable(_)),
    }
}

fn cues_at(look: &Look, frame: f64) -> Vec<Cue> {
    let visuals = look.scene.timeline.visuals_at(frame);
    let graphics = visuals.iter().filter(|visual| is_graphic(&visual.item));
    graphics.map(Cue::of).collect()
}

/// What shows now, then what comes next, then the first frames of graphics that begin soon.
fn cues_ahead(look: &Look) -> Vec<Cue> {
    let direction = if look.rate < 0.0 { -1.0 } else { 1.0 };
    let speed = look.rate.abs().max(1.0);
    let ahead = (AHEAD * speed).min(MOST_AHEAD) as i32;
    let frames = (0..=ahead).map(|step| look.frame + direction * f64::from(step));
    let mut cues: Vec<_> = frames.flat_map(|frame| cues_at(look, frame)).collect();
    cues.extend(entrances(look, direction * speed));
    cues
}

fn entrances(look: &Look, speed: f64) -> Vec<Cue> {
    let timeline = &look.scene.timeline;
    let reach = LOAD_BEFORE * timeline.project().canvas.fps * speed;
    let (now, then) = (look.frame, look.frame + reach);
    let coming = timeline.items_in(now.min(then)..now.max(then));
    let graphics = coming
        .into_iter()
        .filter(|playing| is_graphic(&playing.item));
    let first = graphics.filter_map(|playing| {
        let is_forwards = speed > 0.0;
        let is_coming = if is_forwards {
            playing.frames.start > now
        } else {
            playing.frames.end <= now
        };
        is_coming.then(|| Cue {
            local: if is_forwards {
                0.0
            } else {
                playing.item.duration
            },
            item: playing.item,
        })
    });
    first.collect()
}

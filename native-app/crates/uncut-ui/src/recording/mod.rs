//! A recording of this Mac, from the choice of what to record to the take on the timeline.

mod choice;
mod for_agent;
mod live;
mod taking;
mod unfinished;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext as _, Context, SharedString, Task, Window};
use uncut_media::capture::{Access, Part, Recorder, Right, Source};
use uncut_model::Id;
use uncut_protocol::UnfinishedTake;

pub use self::choice::{BarPlace, Choice, OfPhone, Phone, Pick, There};
use self::for_agent::Asked;
pub use self::live::{Live, pixels};
use self::taking::Taking;
use crate::desk::{Models, Section};
use crate::host::{TakeFolders, WindowHost};
use crate::preferences::{prefer, preferences};
use crate::session::Switched;

/// How often a meter, a clock and a camera's picture are looked at.
const TICK: Duration = Duration::from_millis(66);
const LOOK_AGAIN: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Idle,
    /// macOS asks the user.
    Asking,
    /// The seconds left.
    Countdown(u32),
    /// The device of this part hasn't sent anything yet.
    Waiting(Option<Part>),
    Recording,
    Paused,
    Saving,
}

pub struct Recording {
    pub(super) models: Models,
    pub(super) recorder: Arc<dyn Recorder>,
    pub(super) folders: Arc<dyn TakeFolders>,
    choice: Choice,
    there: There,
    source: Option<Source>,
    access: HashMap<Right, Access>,
    phase: Phase,
    problem: Option<SharedString>,
    pub live: Live,
    taking: Option<Taking>,
    /// The recording of an agent that this window looks after.
    asked: Option<Asked>,
    /// Takes that an earlier run of Uncut couldn't add.
    unfinished: Vec<UnfinishedTake>,
    pointing: Option<Task<()>>,
    /// Items that will be selected as soon as the project has them.
    placed: Vec<Id>,
    is_shown: bool,
    looking: Option<Task<()>>,
    ticking: Option<Task<()>>,
}

impl Recording {
    pub fn new(models: &Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_in(&models.desk, window, |this, _, window, cx| {
            this.follow_the_section(window, cx);
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            this.follow_the_section(window, cx);
        })
        .detach();
        cx.observe(&models.session, |this, _, cx| {
            this.select_placed(cx);
            this.follow_project(cx);
        })
        .detach();
        cx.observe_in(&models.talk, window, |this, _, window, cx| {
            this.follow_agents(window, cx);
        })
        .detach();
        cx.subscribe_in(
            &models.session,
            window,
            |this, _, _: &Switched, window, cx| {
                this.offer_unfinished(window, cx);
            },
        )
        .detach();
        cx.on_release(|this, cx| this.let_go(cx)).detach();
        let mut choice = preferences(cx).recording.clone();
        choice.source = choice.source.filter(|source| source.starts_with("screen:"));
        Self {
            models: models.clone(),
            recorder: Arc::clone(&models.studio.recorder),
            folders: Arc::clone(&models.studio.folders),
            choice,
            there: There::default(),
            source: None,
            access: HashMap::new(),
            phase: Phase::Idle,
            problem: None,
            live: Live::default(),
            taking: None,
            asked: None,
            unfinished: Vec::new(),
            pointing: None,
            placed: Vec::new(),
            is_shown: false,
            looking: None,
            ticking: None,
        }
    }

    pub fn recorder(&self) -> Arc<dyn Recorder> {
        Arc::clone(&self.recorder)
    }

    pub fn host(&self) -> Rc<dyn WindowHost> {
        Rc::clone(&self.models.host)
    }

    /// What the take that runs records, or the next one.
    pub fn wanted(&self) -> Choice {
        match &self.taking {
            Some(taking) => taking.choice.clone(),
            None => self.choice.among(&self.there),
        }
    }

    /// What is recorded, in a few words.
    pub fn subject(&self) -> String {
        let chosen = || {
            self.source
                .as_ref()
                .filter(|_| self.choice.source.is_some())
        };
        let source = match &self.taking {
            Some(taking) => taking.source.as_ref(),
            None => chosen(),
        };
        if let Some(source) = source {
            return source.name.clone();
        }
        match self.wanted().parts().first() {
            Some(Part::System) => "Sound of the Mac".to_string(),
            Some(part) => {
                let device = self.wanted().device(*part, &self.there);
                device.unwrap_or_default()
            }
            None => String::new(),
        }
    }

    pub fn keep_bar_place(&mut self, place: BarPlace, cx: &mut Context<Self>) {
        if self.choice.bar != Some(place) {
            self.choice.bar = Some(place);
            prefer(cx, |it| it.recording.bar = Some(place));
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn choice(&self) -> &Choice {
        &self.choice
    }

    pub fn there(&self) -> &There {
        &self.there
    }

    /// The chosen screen or window, once it was found.
    pub fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref()
    }

    /// What macOS doesn't allow of what was chosen. The first of them.
    pub fn missing(&self) -> Option<(Right, Access)> {
        let access = |right: Right| (right, self.access.get(&right).copied());
        let mut rights = self.wanted().rights().into_iter().map(access);
        rights.find_map(|(right, access)| {
            let access = access.filter(|access| *access != Access::Allowed)?;
            Some((right, access))
        })
    }

    pub fn change(&mut self, change: impl FnOnce(&mut Choice), cx: &mut Context<Self>) {
        change(&mut self.choice);
        self.problem = None;
        let kept = self.choice.clone();
        prefer(cx, |it| it.recording = kept);
        self.look(cx);
        self.tune(cx);
        cx.notify();
    }

    pub fn choose_source(&mut self, source: Option<Source>, cx: &mut Context<Self>) {
        let id = source.as_ref().map(|source| source.id.clone());
        self.source = source;
        self.live.forget_source(cx);
        self.change(|choice| choice.source = id, cx);
    }

    /// Devices are only open while their picture and their level are in sight.
    fn follow_the_section(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_shown = self.models.desk.read(cx).section == Section::Record
            && self.models.session.read(cx).open().is_some()
            && (window.is_window_active() || crate::app::is_driven(cx));
        if self.is_shown == is_shown {
            return;
        }
        self.is_shown = is_shown;
        self.look(cx);
        self.tune(cx);
    }

    /// Asks the Mac what is there and what it allows. Off the main thread, as it may take a while.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        if !self.is_shown {
            self.looking = None;
            return;
        }
        let (recorder, source) = (Arc::clone(&self.recorder), self.choice.source.clone());
        self.looking = Some(cx.spawn(async move |this, cx| {
            loop {
                let (asked, wanted) = (Arc::clone(&recorder), source.clone());
                let seen = cx.background_spawn(async move { Seen::now(&*asked, wanted) });
                let seen = seen.await;
                let taken = this.update(cx, |this, cx| this.see(seen, cx));
                if taken.is_err() {
                    return;
                }
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
        }));
    }

    fn see(&mut self, seen: Seen, cx: &mut Context<Self>) {
        self.access.extend(seen.access);
        self.there = seen.there;
        if let Some((source, picture)) = seen.source {
            self.source = Some(source);
            self.live.show_source(picture, cx);
        } else if self.choice.source.is_some() && self.missing().is_none() {
            self.source = None;
            self.live.forget_source(cx);
        }
        self.tune(cx);
        cx.notify();
    }

    /// Opens and closes the devices that are looked at before a take.
    fn tune(&mut self, cx: &mut Context<Self>) {
        let is_wanted = self.is_shown && self.phase == Phase::Idle;
        let allowed = |right| self.access.get(&right) == Some(&Access::Allowed);
        let camera = self.choice.camera.of(&self.there.cameras);
        let camera = camera.filter(|_| is_wanted && allowed(Right::Camera));
        let microphone = self.choice.microphone.of(&self.there.microphones);
        let microphone = microphone.filter(|_| is_wanted && allowed(Right::Microphone));
        let (camera, microphone) = (
            camera.map(|device| device.id.clone()),
            microphone.map(|device| device.id.clone()),
        );
        self.live.open(&self.recorder, camera, microphone, cx);
        self.tick(cx);
    }

    fn is_ticking(&self) -> bool {
        self.live.is_open() || matches!(self.phase, Phase::Recording | Phase::Paused)
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        if !self.is_ticking() {
            self.ticking = None;
            return;
        }
        if self.ticking.is_some() {
            return;
        }
        self.ticking = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let goes_on = this.update(cx, |this, cx| {
                    this.live.read(cx);
                    this.follow_take(cx);
                    cx.notify();
                    this.is_ticking()
                });
                if !matches!(goes_on, Ok(true)) {
                    break;
                }
            }
            this.update(cx, |this, _| this.ticking = None).ok();
        }));
    }

    pub fn ask(&mut self, right: Right, cx: &mut Context<Self>) {
        let recorder = Arc::clone(&self.recorder);
        let answer = cx.background_spawn(async move { recorder.ask(right) });
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.access.insert(right, answer);
                this.look(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn open_settings(&self, right: Right) {
        self.recorder.open_settings(right);
    }

    /// Why the button does nothing now.
    pub fn obstacle(&self) -> Option<SharedString> {
        let wanted = self.wanted();
        if wanted.parts().is_empty() {
            return Some("Choose something to record first".into());
        }
        match self.missing() {
            Some((_, Access::Refused | Access::Restricted)) => {
                return Some("macOS doesn't allow it yet".into());
            }
            Some(_) => return None,
            None => {}
        }
        if self.choice.source.is_some() && self.source.is_none() {
            return Some("That window isn't there any more".into());
        }
        wanted.inputs(&self.there).err().map(Into::into)
    }

    fn select_placed(&mut self, cx: &mut Context<Self>) {
        if self.placed.is_empty() {
            return;
        }
        let has_all = self
            .models
            .session
            .read(cx)
            .kept_board()
            .is_some_and(|board| {
                let tracks = board.project.tracks.iter();
                let items: Vec<_> = tracks.flat_map(|track| &track.items).collect();
                let is_there = |id: &Id| items.iter().any(|item| item.id == *id);
                self.placed.iter().all(is_there)
            });
        if has_all {
            let placed = std::mem::take(&mut self.placed);
            let session = self.models.session.clone();
            cx.defer(move |cx| {
                session.update(cx, |session, cx| session.set_selection(placed, cx));
            });
        }
    }
}

/// What a look at the Mac found.
struct Seen {
    access: Vec<(Right, Access)>,
    there: There,
    source: Option<(Source, Option<crate::host::Pixels>)>,
}

impl Seen {
    /// Blocks.
    fn now(recorder: &dyn Recorder, source: Option<String>) -> Self {
        let rights = [Right::Screen, Right::Camera, Right::Microphone];
        let access: Vec<_> = rights
            .into_iter()
            .map(|right| (right, recorder.access(right)))
            .collect();
        let sees_screens = access.contains(&(Right::Screen, Access::Allowed));
        let sources = match sees_screens && source.is_some() {
            true => recorder.sources().unwrap_or_default(),
            false => Vec::new(),
        };
        let source = source.and_then(|id| {
            let source = sources.iter().find(|source| source.id == id)?.clone();
            let picture = recorder.shot(&id, live::SOURCE_SIZE).map(live::pixels);
            Some((source, picture))
        });
        Self {
            access,
            there: There {
                cameras: recorder.cameras(),
                microphones: recorder.microphones(),
                sources,
            },
            source,
        }
    }
}

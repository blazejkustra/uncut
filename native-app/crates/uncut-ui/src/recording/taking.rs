//! One take: the count down, the recording itself, and its way into the project.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncWindowContext, Context, SharedString, Task,
    WeakEntity, Window,
};
use uncut_media::capture::{
    Access, CaptureProblem, Part, Recorded, Right, SHORTEST_TAKE, Source, SourceKind, Take,
    TakePlan, Waits, nothing_from,
};
use uncut_model::Id;
use uncut_protocol::{
    CaptureSave, CaptureSaveMulti, Client, MultiPart, Refusal, SaveMulti, SaveTake, call,
};

use super::choice::{Choice, files_in, folder_name, kind_of};
use super::unfinished::UNFINISHED;
use super::{Phase, Recording};
use crate::agent::TakeAsked;
use crate::app::is_driven;
use crate::exports::file_name;
use crate::parts::{Popups, Toast};
use crate::shell::record::{open_bar, open_count, where_is};

const COUNT: u32 = 3;
const SECOND: Duration = Duration::from_secs(1);
const LOOK_AT_DEVICES: Duration = Duration::from_millis(50);
const LOOK_AT_PLAYER: Duration = Duration::from_millis(5);
/// The recording starts without the player when it isn't there by then.
const LONGEST_START: Duration = Duration::from_secs(2);

pub(super) struct Taking {
    pub choice: Choice,
    pub source: Option<Source>,
    pub agent: Option<TakeAsked>,
    take: Option<Box<dyn Take>>,
    waits: Waits,
    project: String,
    /// Of a take with several files.
    pub folder: Option<PathBuf>,
    parts: Vec<(Part, Option<String>)>,
    files: Vec<(Part, PathBuf)>,
    /// The frame of the timeline where it began.
    at: f64,
    plays: bool,
    /// Of the preview, before it was muted.
    volume: Option<f32>,
    is_minimised: bool,
    home: AnyWindowHandle,
    windows: Vec<AnyWindowHandle>,
    pub seconds: f64,
    work: Option<Task<()>>,
}

impl Taking {
    fn name_of(&self, part: Part) -> String {
        let named = self.parts.iter().find(|(it, _)| *it == part);
        let name = named.and_then(|(_, name)| name.clone());
        name.unwrap_or_else(|| "the device".into())
    }

    fn said(&self, problem: &CaptureProblem) -> SharedString {
        match problem {
            CaptureProblem::Silent(part @ (Part::Camera | Part::Microphone)) => {
                nothing_from(&self.name_of(*part)).into()
            }
            problem => problem.to_string().into(),
        }
    }

    /// How these files get into the project.
    fn saving(&self, files: Vec<(Part, PathBuf)>) -> SaveMulti {
        let device = |part: Part| {
            let of = self.parts.iter().find(|(it, _)| *it == part);
            of.and_then(|(_, device)| device.clone())
        };
        let parts = files.into_iter().map(|(part, path)| MultiPart {
            path: path.to_string_lossy().into_owned(),
            kind: kind_of(part),
            device: device(part),
            offset_ms: 0.0,
            recorded_ms: None,
        });
        let places = self.agent.is_none() && self.choice.places;
        SaveMulti {
            parts: parts.collect(),
            name: None,
            place_at: places.then_some(self.at),
            layout: Some(self.choice.layout),
        }
    }
}

type Preparing = Task<Result<Box<dyn Take>, CaptureProblem>>;
type Saving = Task<Result<Saved, SharedString>>;
/// None when nothing has to be said about it.
type Stop = Option<SharedString>;

struct Saved {
    name: String,
    items: Vec<Id>,
    left_out: Vec<String>,
}

fn gone<E>(_: E) -> Stop {
    None
}

fn refused(right: Right) -> Stop {
    Some(CaptureProblem::NotAllowed(right).to_string().into())
}

impl Recording {
    /// Of the take, without its pauses.
    pub fn seconds(&self) -> f64 {
        self.taking.as_ref().map_or(0.0, |taking| taking.seconds)
    }

    #[cfg(feature = "driver")]
    pub fn volume(&self, cx: &gpui::App) -> f32 {
        self.models.transport.read(cx).volume()
    }

    pub fn is_busy(&self) -> bool {
        self.phase != Phase::Idle
    }

    pub fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.obstacle().is_none() {
            let source = self.source.clone().filter(|_| self.choice.source.is_some());
            self.take(self.choice.clone(), source, None, window, cx);
        }
    }

    pub(super) fn take(
        &mut self,
        choice: Choice,
        source: Option<Source>,
        agent: Option<TakeAsked>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy() {
            return;
        }
        let session = self.models.session.read(cx);
        let Some(project) = session.open().map(|open| open.snapshot.dir.clone()) else {
            return;
        };
        let choice = choice.among(&self.there);
        let parts = choice.parts().into_iter();
        let device = |part| match part {
            Part::Screen => source.as_ref().map(|source| source.name.clone()),
            part => choice.device(part, &self.there),
        };
        let parts: Vec<_> = parts.map(|part| (part, device(part))).collect();
        Popups::close_about(UNFINISHED, window, cx);
        self.problem = None;
        self.phase = Phase::Asking;
        self.taking = Some(Taking {
            choice,
            source,
            agent,
            take: None,
            waits: Waits::default(),
            project,
            folder: None,
            parts,
            files: Vec::new(),
            at: 0.0,
            plays: false,
            volume: None,
            is_minimised: false,
            home: window.window_handle(),
            windows: Vec::new(),
            seconds: 0.0,
            work: None,
        });
        self.tune(cx);
        let work = cx.spawn_in(window, async move |this, cx| {
            if let Err(why) = Self::take_it(&this, cx).await {
                this.update(cx, |this, cx| this.give_up(why, cx)).ok();
            }
        });
        if let Some(taking) = &mut self.taking {
            taking.work = Some(work);
        }
        cx.notify();
    }

    async fn take_it(this: &WeakEntity<Self>, cx: &mut AsyncWindowContext) -> Result<(), Stop> {
        Self::ask_for_rights(this, cx).await?;
        let left_out = Self::open_windows(this, cx).await?;
        let preparing = this
            .update_in(cx, |this, window, cx| {
                this.step_back(window, cx);
                this.prepare(left_out, cx)
            })
            .map_err(gone)??;
        for left in (1..=COUNT).rev() {
            this.update(cx, |this, cx| this.enter(Phase::Countdown(left), cx))
                .map_err(gone)?;
            cx.background_executor().timer(SECOND).await;
        }
        while !preparing.is_ready() {
            this.update(cx, Self::wait_for_devices).map_err(gone)?;
            cx.background_executor().timer(LOOK_AT_DEVICES).await;
        }
        let take = match preparing.await {
            Ok(take) => take,
            Err(problem) => {
                let why = this.read_with(cx, |this, _| Some(this.taking.as_ref()?.said(&problem)));
                return Err(why.map_err(gone)?);
            }
        };
        let plays = this
            .update(cx, |this, cx| {
                this.close_count(cx);
                this.start_player(cx)
            })
            .map_err(gone)?;
        if plays {
            Self::until_it_plays(this, cx).await?;
        }
        this.update(cx, |this, cx| this.begin(take, cx))
            .map_err(gone)
    }

    fn wait_for_devices(&mut self, cx: &mut Context<Self>) {
        let part = self.taking.as_ref().and_then(|it| it.waits.part());
        if self.phase != Phase::Waiting(part) {
            self.close_count(cx);
            self.enter(Phase::Waiting(part), cx);
        }
    }

    /// The name of the device that the take waits for.
    pub fn awaited(&self) -> Option<String> {
        match self.phase {
            Phase::Waiting(part) => Some(self.taking.as_ref()?.name_of(part?)),
            _ => None,
        }
    }

    async fn ask_for_rights(
        this: &WeakEntity<Self>,
        cx: &mut AsyncWindowContext,
    ) -> Result<(), Stop> {
        let (recorder, rights) = this
            .read_with(cx, |this, _| {
                (this.recorder.clone(), this.wanted().rights())
            })
            .map_err(gone)?;
        for right in rights {
            let asked = recorder.clone();
            let answer = cx.background_spawn(async move {
                match asked.access(right) {
                    Access::NotAsked => asked.ask(right),
                    known => known,
                }
            });
            let answer = answer.await;
            this.update(cx, |this, _| this.access.insert(right, answer))
                .map_err(gone)?;
            if answer != Access::Allowed {
                return Err(refused(right));
            }
        }
        Ok(())
    }

    /// The small recorder and the count down. Returns their numbers, as they stay out of the
    /// picture.
    async fn open_windows(
        this: &WeakEntity<Self>,
        cx: &mut AsyncWindowContext,
    ) -> Result<Vec<u32>, Stop> {
        let opening = this
            .update_in(cx, |this, window, cx| {
                let recording = cx.entity();
                let source = this
                    .taking
                    .as_ref()
                    .and_then(|taking| taking.source.as_ref());
                let place = source.map(|source| where_is(source, &this.there.sources));
                let count = place.map(|place| open_count(&recording, place, cx));
                let bar = open_bar(&recording, this.wanted().bar, window, cx);
                [Some(bar), count]
            })
            .map_err(gone)?;
        let mut numbers = Vec::new();
        for opening in opening.into_iter().flatten() {
            let (window, number) = opening
                .await
                .map_err(|_| Some("The recorder didn't open. Try again.".into()))?;
            numbers.extend(number);
            this.update(cx, |this, _| {
                if let Some(taking) = &mut this.taking {
                    taking.windows.push(window);
                }
            })
            .map_err(gone)?;
        }
        Ok(numbers)
    }

    /// The editor makes room when a screen is recorded and the project doesn't play along.
    fn step_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(taking) = &mut self.taking else {
            return;
        };
        let source = taking.source.as_ref();
        let is_screen = source.is_some_and(|it| it.kind == SourceKind::Screen);
        if is_screen && !taking.choice.plays() && !is_driven(cx) {
            taking.is_minimised = true;
            window.minimize_window();
        }
    }

    fn prepare(&mut self, left_out: Vec<u32>, cx: &mut Context<Self>) -> Result<Preparing, Stop> {
        let Some(taking) = &mut self.taking else {
            return Err(None);
        };
        let inputs = taking.choice.inputs(&self.there);
        let inputs = inputs.map_err(|why| Some(why.into()))?;
        let own = folder_name(&inputs);
        let folder = self
            .folders
            .make(Path::new(&taking.project), own.as_deref());
        let folder = folder.map_err(|why| Some(why.into()))?;
        taking.folder = own.map(|_| folder.clone());
        let inputs = files_in(&folder, inputs);
        let files = inputs
            .iter()
            .map(|(input, file)| (input.part(), file.clone()));
        taking.files = files.collect();
        let plan = TakePlan {
            fps: self.models.transport.read(cx).fps(),
            inputs,
            left_out,
        };
        let (recorder, waits) = (self.recorder.clone(), taking.waits.clone());
        Ok(cx.background_spawn(async move { recorder.prepare(&plan, &waits) }))
    }

    fn enter(&mut self, phase: Phase, cx: &mut Context<Self>) {
        self.phase = phase;
        let (desk, is_busy) = (self.models.desk.clone(), self.is_busy());
        desk.update(cx, |desk, cx| desk.note_recording(is_busy, cx));
        self.tick(cx);
        cx.notify();
    }

    fn close_count(&mut self, cx: &mut Context<Self>) {
        let count = self.taking.as_mut().map(|taking| {
            let after_bar = taking.windows.len().min(1);
            taking.windows.split_off(after_bar)
        });
        close(count.into_iter().flatten(), cx);
    }

    /// False when nothing plays along.
    fn start_player(&mut self, cx: &mut Context<Self>) -> bool {
        let transport = self.models.transport.clone();
        let Some(taking) = &mut self.taking else {
            return false;
        };
        let (plays, mutes) = (taking.choice.plays(), taking.choice.mutes);
        transport.update(cx, |transport, cx| {
            transport.seek(transport.frame(), cx);
            taking.at = transport.frame();
            taking.plays = plays && taking.at + 1.0 < transport.end();
            if !taking.plays {
                transport.pause();
                return;
            }
            if mutes {
                taking.volume = Some(transport.volume());
                transport.set_volume(0.0, cx);
            }
            transport.player().play(1.0);
        });
        taking.plays
    }

    /// The take begins with a frame that is seen and heard, however long the player needs to get
    /// going.
    async fn until_it_plays(
        this: &WeakEntity<Self>,
        cx: &mut AsyncWindowContext,
    ) -> Result<(), Stop> {
        let turns = LONGEST_START.as_millis() / LOOK_AT_PLAYER.as_millis();
        for _ in 0..turns {
            let is_moving = this
                .read_with(cx, |this, cx| {
                    let now = this.models.transport.read(cx).player().position();
                    now.rate != 0.0 && !now.waiting
                })
                .map_err(gone)?;
            if is_moving {
                break;
            }
            cx.background_executor().timer(LOOK_AT_PLAYER).await;
        }
        Ok(())
    }

    fn begin(&mut self, mut take: Box<dyn Take>, cx: &mut Context<Self>) {
        let Some(taking) = &mut self.taking else {
            return;
        };
        if taking.plays {
            let player = self.models.transport.read(cx).player().clone();
            taking.at = player.position().frame.max(0.0).round();
        }
        take.begin();
        taking.take = Some(take);
        let note = taking.saving(taking.files.clone());
        self.folders.note(Path::new(&taking.project), &note);
        self.enter(Phase::Recording, cx);
    }

    /// Once a tick.
    pub(super) fn follow_take(&mut self, cx: &mut Context<Self>) {
        let Some(taking) = &mut self.taking else {
            return;
        };
        let Some(take) = &taking.take else {
            return;
        };
        taking.seconds = take.seconds();
        let longest = taking.agent.as_ref().map(|asked| asked.seconds);
        self.live.hear(take.level());
        if take.problem().is_some() || longest.is_some_and(|it| taking.seconds >= it) {
            self.stop(cx);
        }
    }

    pub fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            Phase::Recording => self.pause(cx),
            Phase::Paused => self.go_on(cx),
            _ => {}
        }
    }

    fn pause(&mut self, cx: &mut Context<Self>) {
        if let Some(taking) = &mut self.taking
            && let Some(take) = &mut taking.take
        {
            take.pause();
            taking.seconds = take.seconds();
            if taking.plays {
                self.models.transport.read(cx).pause();
            }
        }
        self.enter(Phase::Paused, cx);
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        let Some(taking) = &mut self.taking else {
            return;
        };
        if !taking.plays {
            self.resume(cx);
            return;
        }
        let seconds = taking.take.as_ref().map_or(0.0, |take| take.seconds());
        let at = taking.at;
        self.models.transport.update(cx, |transport, cx| {
            transport.seek(at + seconds * transport.fps(), cx);
            transport.player().play(1.0);
        });
        let home = taking.home;
        let this = cx.weak_entity();
        home.update(cx, |_, window, cx| {
            window
                .spawn(cx, async move |cx| {
                    if Self::until_it_plays(&this, cx).await.is_ok() {
                        this.update(cx, |this, cx| this.resume(cx)).ok();
                    }
                })
                .detach();
        })
        .ok();
    }

    fn resume(&mut self, cx: &mut Context<Self>) {
        if self.phase != Phase::Paused {
            return;
        }
        if let Some(take) = self.taking.as_mut().and_then(|it| it.take.as_mut()) {
            take.resume();
        }
        self.enter(Phase::Recording, cx);
    }

    /// Ends the take and keeps it.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            Phase::Recording | Phase::Paused => {}
            Phase::Asking | Phase::Countdown(_) | Phase::Waiting(_) => return self.cancel(cx),
            Phase::Idle | Phase::Saving => return,
        }
        let take = self.taking.as_mut().and_then(|taking| taking.take.take());
        let Some(take) = take else {
            return self.give_up(None, cx);
        };
        self.rest_player(cx);
        self.enter(Phase::Saving, cx);
        let stopped = take.problem();
        let recorded = cx.background_spawn(async move { take.finish() });
        let is_for_agent = self.is_for_agent();
        let work = cx.spawn(async move |this, cx| {
            let recorded = recorded.await;
            if is_for_agent {
                this.update(cx, |this, cx| this.give_to_agent(recorded, cx))
                    .ok();
                return;
            }
            let stopped = stopped.map(|why| format!("The recording stopped. {why}"));
            let lost = recorded.iter().flat_map(|it| &it.lost);
            let lost = lost.map(ToString::to_string);
            let troubles = stopped.into_iter().chain(lost).collect();
            let saving = this.update(cx, |this, cx| this.save(recorded, cx));
            let saved = match saving {
                Ok(Ok(saving)) => saving.await,
                Ok(Err(why)) => Err(why),
                Err(_) => return,
            };
            this.update(cx, |this, cx| this.saved(saved, troubles, cx))
                .ok();
        });
        if let Some(taking) = &mut self.taking {
            taking.work = Some(work);
        }
    }

    fn save(
        &mut self,
        recorded: Result<Recorded, CaptureProblem>,
        cx: &mut Context<Self>,
    ) -> Result<Saving, SharedString> {
        let recorded = recorded.map_err(|problem| problem.to_string())?;
        let taking = self.taking.as_mut().ok_or("There is no recording.")?;
        taking.seconds = recorded.seconds;
        if recorded.seconds < SHORTEST_TAKE && taking.agent.is_none() {
            match &taking.folder {
                Some(folder) => self.folders.remove(folder),
                None => recorded
                    .parts
                    .iter()
                    .for_each(|it| self.folders.remove(&it.path)),
            }
            return Err("That was shorter than a second, so it wasn't kept.".into());
        }
        let files = recorded.parts.iter();
        let mut take = taking.saving(files.map(|it| (it.part, it.path.clone())).collect());
        for part in &mut take.parts {
            part.recorded_ms = Some(recorded.seconds * 1000.0);
        }
        let kept = match &taking.folder {
            Some(folder) => folder.clone(),
            None => recorded
                .parts
                .first()
                .map(|it| it.path.clone())
                .unwrap_or_default(),
        };
        let client = self.models.session.read(cx).client.clone();
        let adding = add(&client, take);
        let kept = file_name(&kept.to_string_lossy()).to_string();
        Ok(cx.background_spawn(async move {
            adding.await.map_err(|refusal| {
                let why = refusal.message;
                format!("The recording wasn't added. {why} It is in media/captures as {kept}.")
                    .into()
            })
        }))
    }

    fn saved(
        &mut self,
        saved: Result<Saved, SharedString>,
        mut troubles: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let home = self.taking.as_ref().map(|taking| taking.home);
        let places = self.wanted().places;
        self.leave(cx);
        let toast = match saved {
            Err(problem) => {
                if !troubles.iter().any(|it| it.contains(&*problem)) {
                    troubles.push(problem.to_string());
                }
                Toast::error(troubles.join(" "))
            }
            Ok(saved) => {
                self.placed = saved.items;
                self.select_placed(cx);
                let place = if places {
                    "on the timeline"
                } else {
                    "in Media"
                };
                let done = format!("{} is {place}.", saved.name);
                troubles.extend(saved.left_out);
                if troubles.is_empty() {
                    Toast::new(done)
                } else {
                    troubles.push(done);
                    Toast::error(troubles.join(" "))
                }
            }
        };
        say(home, toast, cx);
    }

    /// Ends the take and keeps nothing.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.phase != Phase::Saving {
            if self.is_for_agent() {
                self.tell_agent(Err("The user cancelled the recording.".to_string()), cx);
            }
            self.give_up(None, cx);
        }
    }

    fn give_up(&mut self, why: Stop, cx: &mut Context<Self>) {
        self.rest_player(cx);
        let home = self.taking.as_ref().map(|taking| {
            taking.waits.give_up();
            taking.home
        });
        let take = self.taking.as_mut().and_then(|taking| taking.take.take());
        let folder = self.taking.as_mut().and_then(|taking| taking.folder.take());
        let folders = self.folders.clone();
        cx.background_spawn(async move {
            drop(take);
            if let Some(folder) = folder {
                folders.remove(&folder);
            }
        })
        .detach();
        if let Some(why) = why.as_ref().filter(|_| self.is_for_agent()) {
            self.tell_agent(Err(why.to_string()), cx);
        }
        self.leave(cx);
        if let Some(why) = why {
            say(home, Toast::error(why), cx);
        }
    }

    fn rest_player(&mut self, cx: &mut Context<Self>) {
        let Some(taking) = &mut self.taking else {
            return;
        };
        let volume = taking.volume.take();
        let plays = std::mem::take(&mut taking.plays);
        self.models.transport.update(cx, |transport, cx| {
            if plays {
                transport.pause();
            }
            if let Some(volume) = volume {
                transport.set_volume(volume, cx);
            }
        });
    }

    /// Everything is as before the take.
    pub(super) fn leave(&mut self, cx: &mut Context<Self>) {
        if let Some(taking) = self.taking.take() {
            close(taking.windows, cx);
            if taking.is_minimised {
                let home = taking.home;
                cx.defer(move |cx| {
                    home.update(cx, |_, window, _| window.activate_window())
                        .ok();
                });
            }
        }
        self.enter(Phase::Idle, cx);
        self.look(cx);
        self.tune(cx);
        self.look_for_unfinished(cx);
    }

    /// A window that closes, or a project, ends its take. The files stay in the project's folder.
    pub(super) fn let_go(&mut self, cx: &mut App) {
        let Some(mut taking) = self.taking.take() else {
            return;
        };
        taking.waits.give_up();
        close(std::mem::take(&mut taking.windows), cx);
        if let Some(take) = taking.take.take() {
            let finishing = std::thread::spawn(move || take.finish().map(drop));
            if finishing.join().is_err() {
                eprintln!("A recording didn't end well.");
            }
        }
    }

    pub(super) fn follow_project(&mut self, cx: &mut Context<Self>) {
        let Some(taking) = &self.taking else {
            return;
        };
        let open = self.models.session.read(cx).open();
        if open.is_none_or(|open| open.snapshot.dir != taking.project) {
            self.rest_player(cx);
            self.let_go(cx);
            self.enter(Phase::Idle, cx);
        }
    }
}

fn close(windows: impl IntoIterator<Item = AnyWindowHandle>, cx: &mut App) {
    let windows: Vec<_> = windows.into_iter().collect();
    cx.defer(move |cx| {
        for window in windows {
            window
                .update(cx, |_, window, _| window.remove_window())
                .ok();
        }
    });
}

fn say(home: Option<AnyWindowHandle>, toast: Toast, cx: &mut App) {
    cx.defer(move |cx| {
        if let Some(home) = home {
            home.update(cx, |_, window, cx| Popups::toast(toast, window, cx))
                .ok();
        }
    });
}

fn add(
    client: &std::sync::Arc<dyn Client>,
    take: SaveMulti,
) -> impl Future<Output = Result<Saved, Refusal>> + Send + 'static {
    let mut take = take;
    let place_at = take.place_at;
    let single = (take.parts.len() == 1).then(|| take.parts.remove(0));
    let single = single.map(|part| {
        let take = SaveTake {
            path: part.path,
            kind: part.kind,
            name: None,
            device: part.device,
            place_at,
        };
        call::<CaptureSave>(client, take)
    });
    let several = single
        .is_none()
        .then(|| call::<CaptureSaveMulti>(client, take));
    async move {
        if let Some(single) = single {
            let saved = single.await?;
            return Ok(Saved {
                name: saved.name,
                items: saved.item_id.into_iter().collect(),
                left_out: Vec::new(),
            });
        }
        let several = several.expect("a take has parts");
        let saved = several.await?;
        Ok(Saved {
            name: saved.name,
            items: saved.items.into_iter().map(|item| item.item_id).collect(),
            left_out: saved.left_out,
        })
    }
}

//! The render thread: at every tick the picture that is due, in the window's layer, and the
//! playhead with it. It never waits for a decoder, a file or a lock.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use uncut_audio::HostTime;
use uncut_core::clip_box::Rect;
use uncut_media::first_able;
use uncut_media::trouble;
use uncut_model::Media;
use uncut_render::{
    Compositor, FramePlan, FrameSet, Gpu, Picture, PlaneImporter, RenderError, Target as Canvas,
    upload_importer,
};
use uncut_scene::Fonts;
use wgpu::{TextureFormat, TextureView};

use super::control::Order;
use super::drawings::Drawings;
use super::link::{Link, Scene, Task};
use super::rehearsal::RehearsalParts;
use super::screen::Screen;
use super::stats::Counters;
use super::target::{Gathered, Ledger, Target, gather, is_same_picture, seek};
use super::transport::{Moment, Transport};
use super::{PICTURE_LIMIT, View};
use crate::files::Files;
use crate::{
    EngineError, MediaLibrary, Pacer, Planned, Planner, Platform, PlayheadTrack, Tick, timer_pacer,
};

/// A cut never flashes: the picture before it stays this long while the next one is missing.
const HOLD: Duration = Duration::from_millis(150);
/// Without a window the playhead still moves, at this rate.
const TICKS_WITHOUT_SCREEN: f64 = 60.0;
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

type MakeImporter = Arc<dyn Fn() -> Result<Box<dyn PlaneImporter>, RenderError> + Send + Sync>;

pub fn start(
    platform: &Platform,
    (library, files): (Arc<dyn MediaLibrary>, Arc<Files>),
    transport: Arc<Transport>,
    counters: Arc<Counters>,
    control: Sender<Order>,
) -> Result<Arc<Link>, EngineError> {
    let (tasks, asked) = unbounded();
    let pacer = timer_pacer(TICKS_WITHOUT_SCREEN);
    let link = Link::new(tasks, pacer.waker());
    let seen = Arc::clone(&library);
    let parts = Parts {
        gpu: Arc::clone(&platform.gpu),
        importer: Arc::clone(&platform.importer),
        transport,
        counters,
        control,
        tasks: asked,
        link: Arc::clone(&link),
        library: seen,
    };
    let drawings = Drawings::new(RehearsalParts {
        library,
        files,
        decoders: first_able(platform.decoders.clone()),
        link: Arc::clone(&link),
    });
    thread::Builder::new()
        .name("uncut-render".into())
        .spawn(move || Renderer::new(parts, pacer, drawings).run())
        .map_err(|error| {
            EngineError::Refused(format!(
                "The preview can't draw: {}.",
                trouble::reason(&error)
            ))
        })?;
    Ok(link)
}

struct Parts {
    gpu: Arc<Gpu>,
    importer: MakeImporter,
    transport: Arc<Transport>,
    counters: Arc<Counters>,
    control: Sender<Order>,
    tasks: Receiver<Task>,
    link: Arc<Link>,
    library: Arc<dyn MediaLibrary>,
}

struct Renderer {
    parts: Parts,
    pacer: Box<dyn Pacer>,
    compositor: Option<Compositor>,
    has_told_failure: bool,
    screen: Option<Box<dyn Screen>>,
    /// Of the layer, once it was told.
    size: Option<(u32, u32)>,
    view: Option<View>,
    playhead: Option<PlayheadTrack>,
    placed: Option<Rect>,
    scene: Option<Arc<Scene>>,
    /// The number of the program the scene is of.
    program: u64,
    planner: Option<(Arc<Fonts>, Planner)>,
    drawings: Drawings,
    moment: Moment,
    /// The moment is an old one, since somebody was changing the transport.
    is_behind: bool,
    target: Target,
    shown: Option<Shown>,
    /// The layer has to be drawn again although the picture is the same.
    is_dirty: bool,
    held_since: Option<Instant>,
    /// The last jump whose picture was whole.
    drawn_jump: u64,
    last_tick: Option<HostTime>,
    ledger: Ledger,
    /// The jump whose pictures were told to be ready.
    told_ready: Option<u64>,
    requests: Vec<Request>,
}

struct Shown {
    plan: FramePlan,
    frames: FrameSet,
}

struct Request {
    reply: Sender<Option<Picture>>,
    since: Instant,
}

/// Once for a format, on a thread and a compositor of its own, so that no picture waits for it. The
/// system keeps the programs it compiles for all of them.
fn warm_up(gpu: Arc<Gpu>, format: TextureFormat) {
    static WARMED: Mutex<Vec<TextureFormat>> = Mutex::new(Vec::new());
    let mut warmed = WARMED.lock().unwrap_or_else(PoisonError::into_inner);
    if warmed.contains(&format) {
        return;
    }
    warmed.push(format);
    let work = move || {
        let warmed = Compositor::new(gpu, upload_importer());
        warmed.and_then(|mut compositor| compositor.warm_up(format))
    };
    // When this fails the first pictures only take a little longer.
    let _ = thread::Builder::new().name("uncut-warm".into()).spawn(work);
}

impl Renderer {
    fn new(parts: Parts, pacer: Box<dyn Pacer>, drawings: Drawings) -> Self {
        Self {
            moment: parts.transport.moment(HostTime::now()),
            parts,
            pacer,
            compositor: None,
            has_told_failure: false,
            screen: None,
            size: None,
            view: None,
            playhead: None,
            placed: None,
            scene: None,
            program: 0,
            planner: None,
            drawings,
            is_behind: false,
            target: Target::new(),
            shown: None,
            is_dirty: false,
            held_since: None,
            drawn_jump: 0,
            last_tick: None,
            ledger: Ledger::default(),
            told_ready: None,
            requests: Vec::new(),
        }
    }

    fn run(mut self) {
        let made = (self.parts.importer)()
            .and_then(|importer| Compositor::new(Arc::clone(&self.parts.gpu), importer));
        match made {
            Ok(compositor) => self.compositor = Some(compositor),
            Err(error) => self.tell_failure(&error),
        }
        loop {
            let tick = self.pacer.wait();
            while let Ok(task) = self.parts.tasks.try_recv() {
                if matches!(task, Task::Quit) {
                    return;
                }
                self.accept(task);
            }
            self.answer_resize();
            match tick {
                Tick::Draw(due) => self.tick(due),
                Tick::Woken => self.look(),
            }
            self.answer_requests();
            self.pace();
        }
    }

    fn accept(&mut self, task: Task) {
        match task {
            Task::Scene(scene) => self.set_scene(scene),
            Task::View(view) => {
                let has_the_layers_size = self.size.is_none_or(|size| size == view.layer);
                self.is_dirty |= has_the_layers_size && self.view != Some(view);
                self.view = Some(view);
            }
            Task::Playhead(playhead) => self.set_playhead(playhead),
            Task::Attach(screen, pacer) => self.attach(screen, pacer),
            Task::Detach(number) => self.detach(number),
            Task::Redraw => self.is_dirty = true,
            Task::Settle => self.settle(),
            Task::Clear(program) => self.clear(program),
            Task::Picture(reply) => self.requests.push(Request {
                reply,
                since: Instant::now(),
            }),
            Task::Quit => {}
        }
    }

    fn set_scene(&mut self, scene: Arc<Scene>) {
        let is_edited = self
            .scene
            .as_ref()
            .is_none_or(|before| !Arc::ptr_eq(&before.timeline, &scene.timeline));
        if is_edited {
            self.target.renew();
        }
        self.program = scene.program;
        self.drawings.set_timeline(&scene.timeline);
        self.scene = Some(scene);
    }

    fn attach(&mut self, screen: Box<dyn Screen>, pacer: Box<dyn Pacer>) {
        if let Some(compositor) = &self.compositor {
            warm_up(Arc::clone(compositor.gpu()), screen.format());
        }
        self.screen = Some(screen);
        self.size = None;
        self.is_dirty = true;
        self.use_pacer(pacer);
    }

    fn detach(&mut self, number: u64) {
        let is_shown = self.screen.as_ref().is_some_and(|it| it.number() == number);
        if is_shown {
            self.screen = None;
            self.use_pacer(timer_pacer(TICKS_WITHOUT_SCREEN));
        }
    }

    fn use_pacer(&mut self, mut pacer: Box<dyn Pacer>) {
        pacer.enter();
        let waker = pacer.waker();
        self.parts.link.set_waker(Arc::clone(&waker));
        self.pacer = pacer;
        // Something may have been sent while the old one was still the one to wake.
        waker();
    }

    /// Ticks only while something moves or is on its way.
    fn pace(&mut self) {
        let is_seen = self.screen.is_some() || self.playhead.is_some();
        let is_on_its_way = !self.moment.is_moving && !self.has_arrived();
        let is_awaited = is_on_its_way && (is_seen || !self.requests.is_empty());
        let is_undrawn = self.is_dirty && self.screen.is_some() && self.layer_size().is_some();
        if self.moment.is_moving && is_seen || is_awaited || is_undrawn {
            self.pacer.run();
        } else {
            self.pacer.rest();
            self.last_tick = None;
        }
    }

    /// Whether what stands still shows the frame asked for last.
    fn has_arrived(&self) -> bool {
        self.program == self.moment.program
            && self.target.is_reached
            && self.target.is_of(&self.moment)
    }

    /// Between ticks: whatever stands still is drawn at once, what plays waits for its tick. A
    /// display that sleeps gives none, so somebody who asks for the picture doesn't wait for it.
    fn look(&mut self) {
        let was_moving = self.moment.is_moving;
        self.follow_transport(HostTime::now());
        if !self.moment.is_moving || !self.requests.is_empty() {
            self.draw(None);
        }
        if was_moving && !self.moment.is_moving {
            self.settle();
        }
    }

    fn tick(&mut self, due: HostTime) {
        let was_moving = self.moment.is_moving;
        self.follow_transport(due);
        let gap = self.last_tick.filter(|_| was_moving);
        let gap = gap.map(|last| due.0.saturating_sub(last.0));
        self.last_tick = Some(due);
        if let Some(gap) = gap.filter(|_| self.moment.is_moving) {
            self.parts.counters.note_gap(gap);
        }
        self.draw(gap);
        if HostTime::now() > due && self.moment.is_moving {
            self.parts.counters.add_late();
        }
        if was_moving && !self.moment.is_moving {
            self.settle();
        }
    }

    fn follow_transport(&mut self, due: HostTime) {
        match self.parts.transport.moment_without_waiting(due) {
            Some(moment) => {
                self.moment = moment;
                self.is_behind = false;
            }
            None => {
                self.is_behind = true;
                self.parts.link.wake();
            }
        }
        self.place_playhead();
    }

    /// `gap` is the time since the last tick while it plays, in nanoseconds.
    fn draw(&mut self, gap: Option<u64>) {
        let has_to_seek = self.target.follow(&self.moment);
        self.drawings.catch_up();
        let Some(planned) = self.plan() else {
            self.draw_nothing();
            return;
        };
        let Some(scene) = self.scene.clone() else {
            return;
        };
        if has_to_seek {
            seek(&scene, &planned.pictures);
            self.ledger.clear();
        }
        let mut gathered = gather(&scene, &planned.pictures, self.target.stays);
        self.add_drawings(&scene, &planned, &mut gathered);
        self.tell_news(&planned, &gathered);
        if self.moment.is_moving {
            self.account(&planned, &gathered, gap);
        }
        if self.is_worth_drawing(&gathered) {
            self.show(planned.plan, gathered.frames);
        }
        let is_overtaken = self.target.is_reached && !self.target.is_of(&self.moment);
        if is_overtaken && !self.moment.is_moving {
            self.parts.link.wake();
        }
    }

    /// The pictures inside graphics and components, from the thread that draws ahead.
    fn add_drawings(&mut self, scene: &Arc<Scene>, planned: &Planned, gathered: &mut Gathered) {
        let missing = self.drawings.fill(planned, &mut gathered.frames);
        gathered.is_exact &= missing.is_exact;
        gathered.has_gap |= missing.has_gap;
        for (media, error) in &missing.troubles {
            self.tell(Order::Trouble(media.clone(), error.clone()));
        }
        let rate = if self.moment.is_moving {
            self.moment.rate
        } else {
            0.0
        };
        let looked = self
            .drawings
            .look_at(scene, self.target.frame, rate, missing);
        if let Err(error) = looked {
            self.tell(Order::Failed(error.to_string()));
        }
    }

    fn plan(&mut self) -> Option<Planned> {
        let scene = self.scene.as_ref()?;
        let is_planner_old = self
            .planner
            .as_ref()
            .is_none_or(|(fonts, _)| !Arc::ptr_eq(fonts, &scene.fonts));
        if is_planner_old {
            let library = Arc::clone(&self.parts.library);
            let planner = Planner::new(Arc::clone(&scene.fonts)).seeing(library);
            self.planner = Some((Arc::clone(&scene.fonts), planner));
        }
        let (_, planner) = self.planner.as_mut()?;
        let markup = |media: &Media| scene.drawings.get(&media.id).cloned();
        let drawings = &mut self.drawings;
        let perform = &mut |visual: &_| drawings.perform(visual);
        Some(planner.plan_with(&scene.timeline, self.target.frame, &markup, perform))
    }

    fn tell_news(&mut self, planned: &Planned, gathered: &Gathered) {
        let is_ready = gathered.is_exact && !self.moment.is_moving;
        if is_ready {
            self.target.is_reached = true;
            if self.told_ready != Some(self.target.jumps) {
                self.told_ready = Some(self.target.jumps);
                self.tell(Order::PicturesReady(self.target.jumps));
            }
        }
        for item in &gathered.promoted {
            self.tell(Order::Promoted(item.clone()));
        }
        for item in &gathered.failed {
            self.tell(Order::LaneFailed(item.clone()));
        }
        for (item, error) in &planned.problems {
            self.tell(Order::Problem(item.clone(), error.clone()));
        }
    }

    fn account(&mut self, planned: &Planned, gathered: &Gathered, gap: Option<u64>) {
        let Some(gap) = gap else {
            return;
        };
        if !gathered.is_exact {
            self.parts.counters.add_stalled(gap);
        }
        let seconds = gap as f64 / 1e9;
        let skipped = self
            .ledger
            .note(&planned.pictures, &gathered.frames, seconds);
        if self.moment.rate == 1.0 {
            self.parts.counters.add_skipped(skipped);
        }
    }

    fn is_worth_drawing(&mut self, gathered: &Gathered) -> bool {
        if gathered.is_exact {
            self.held_since = None;
            self.drawn_jump = self.target.jumps;
            return true;
        }
        if !self.moment.is_moving {
            let has_given_up = self.target.has_waited_long_enough(gathered.has_gap);
            self.target.is_reached |= has_given_up;
            return has_given_up;
        }
        if !gathered.has_gap {
            return true;
        }
        if self.drawn_jump != self.target.jumps {
            return self.target.has_waited_long_enough(true);
        }
        self.held_since.get_or_insert_with(Instant::now).elapsed() >= HOLD
    }

    fn show(&mut self, plan: FramePlan, frames: FrameSet) {
        let is_same = self
            .shown
            .as_ref()
            .is_some_and(|shown| is_same_picture((&shown.plan, &shown.frames), (&plan, &frames)));
        if is_same && !self.is_dirty {
            return;
        }
        self.shown = Some(Shown { plan, frames });
        self.redraw();
    }

    fn draw_nothing(&mut self) {
        self.target.is_reached = true;
        if self.is_dirty {
            self.redraw();
        }
    }

    fn layer_size(&self) -> Option<(u32, u32)> {
        self.size.or(self.view.map(|view| view.layer))
    }

    fn redraw(&mut self) {
        let Some(size) = self.layer_size() else {
            return;
        };
        let Some(mut screen) = self.screen.take() else {
            return;
        };
        let gpu = Arc::clone(&self.parts.gpu);
        let drawn = screen.show(&gpu, size, &mut |view, format, size| {
            self.paint(view, format, size)
        });
        self.screen = Some(screen);
        match drawn {
            Ok(is_drawn) => {
                self.is_dirty = !is_drawn;
                if is_drawn && self.shown.is_some() {
                    self.parts.counters.add_drawn();
                }
            }
            Err(error) => {
                self.is_dirty = false;
                self.tell_failure(&error);
            }
        }
    }

    fn answer_resize(&mut self) {
        let Some(mut screen) = self.screen.take() else {
            return;
        };
        let gpu = Arc::clone(&self.parts.gpu);
        let answered = screen.answer_resize(&gpu, &mut |view, format, size| {
            self.paint(view, format, size)
        });
        self.screen = Some(screen);
        match answered {
            Ok(None) => {}
            Ok(Some(resized)) => {
                self.size = Some(resized.size);
                self.is_dirty = !resized.is_shown;
            }
            Err(error) => self.tell_failure(&error),
        }
    }

    /// The picture that shows, or the letterbox alone.
    fn paint(
        &mut self,
        view: &TextureView,
        format: TextureFormat,
        size: (u32, u32),
    ) -> Result<(), RenderError> {
        let empty = empty_picture();
        let shown = self.shown.as_ref().unwrap_or(&empty);
        let (picture, letterbox) = self.place(size, shown.plan.canvas);
        let Some(compositor) = &mut self.compositor else {
            return Ok(());
        };
        let canvas = Canvas {
            view,
            format,
            size,
            picture,
            letterbox,
        };
        compositor.compose(&shown.plan, &shown.frames, &canvas)?;
        Ok(())
    }

    /// Where the canvas goes. Until the interface has told for a new size, or for a canvas of
    /// another shape, it is fitted in.
    fn place(&self, size: (u32, u32), canvas: (u32, u32)) -> (Rect, [f32; 4]) {
        let letterbox = self.view.map_or(BLACK, |view| view.letterbox);
        let own = self.view.filter(|view| view.layer == size);
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: f64::from(size.0),
            h: f64::from(size.1),
        };
        let picture = own.map_or_else(
            || fitted_into(whole, canvas),
            |view| in_shape(view.picture, canvas),
        );
        (picture, letterbox)
    }

    fn answer_requests(&mut self) {
        if self.is_behind {
            return;
        }
        let is_waiting = !self.moment.is_moving && !self.has_arrived();
        let requests = std::mem::take(&mut self.requests);
        let (later, now): (Vec<_>, Vec<_>) = requests
            .into_iter()
            .partition(|request| is_waiting && request.since.elapsed() < PICTURE_LIMIT);
        self.requests = later;
        if now.is_empty() {
            return;
        }
        let picture = self.read_back();
        for request in now {
            // Whoever stopped waiting misses it.
            let _ = request.reply.send(picture.clone());
        }
    }

    fn read_back(&mut self) -> Option<Picture> {
        let shown = self.shown.as_ref()?;
        let layer = self.layer_size();
        let layer = layer.unwrap_or(shown.plan.canvas);
        let (place, letterbox) = self.place(layer, shown.plan.canvas);
        let size = (place.w.round() as u32, place.h.round() as u32);
        let compositor = self.compositor.as_mut()?;
        let canvas = compositor
            .read_back(&shown.plan, &shown.frames, size)
            .ok()?;
        Some(framed(&canvas, layer, (place.x, place.y), letterbox))
    }

    fn set_playhead(&mut self, playhead: Option<PlayheadTrack>) {
        if let Some(before) = &self.playhead {
            let is_other = playhead
                .as_ref()
                .is_none_or(|now| !Arc::ptr_eq(&now.layer, &before.layer));
            if is_other {
                before.layer.place(None);
                self.placed = None;
            }
        }
        self.playhead = playhead;
        self.place_playhead();
    }

    fn place_playhead(&mut self) {
        /// Half a point, so that a playhead that creeps isn't moved at every tick.
        const STEP: f64 = 2.0;
        let Some(track) = &self.playhead else {
            return;
        };
        let clip = track.clip;
        let x = track.origin + self.moment.frame * track.per_frame;
        let x = (x * STEP).round() / STEP;
        let is_inside = clip.w > 0.0 && x >= clip.x && x <= clip.x + clip.w;
        let line = is_inside.then_some(Rect {
            x,
            y: clip.y,
            w: 1.0,
            h: clip.h,
        });
        if line != self.placed {
            track.layer.place(line);
            self.placed = line;
        }
    }

    fn clear(&mut self, program: u64) {
        self.program = program;
        self.scene = None;
        self.drawings.clear();
        self.shown = None;
        self.is_dirty = true;
        self.settle();
    }

    /// Lets go of the frames the GPU has finished with.
    fn settle(&mut self) {
        if let Some(compositor) = &mut self.compositor {
            compositor.settle();
        }
    }

    fn tell(&self, order: Order) {
        // The other thread ends together with this one.
        let _ = self.parts.control.send(order);
    }

    fn tell_failure(&mut self, error: &RenderError) {
        if !self.has_told_failure {
            self.has_told_failure = true;
            self.tell(Order::Failed(format!("The preview can't draw: {error}.")));
        }
    }
}

fn empty_picture() -> Shown {
    Shown {
        plan: FramePlan {
            canvas: (16, 9),
            background: [0.0; 4],
            layers: Vec::new(),
        },
        frames: FrameSet::default(),
    }
}

/// The place itself when it has the shape of the canvas, up to rounding.
fn in_shape(place: Rect, canvas: (u32, u32)) -> Rect {
    const ROUNDING: f64 = 2.0;
    let fitted = fitted_into(place, canvas);
    let is_same = place.w - fitted.w <= ROUNDING && place.h - fitted.h <= ROUNDING;
    if is_same { place } else { fitted }
}

fn fitted_into(area: Rect, canvas: (u32, u32)) -> Rect {
    let (across, down) = (f64::from(canvas.0.max(1)), f64::from(canvas.1.max(1)));
    let share = (area.w / across).min(area.h / down);
    let (w, h) = ((across * share).round(), (down * share).round());
    Rect {
        x: area.x + ((area.w - w) / 2.0).round(),
        y: area.y + ((area.h - h) / 2.0).round(),
        w,
        h,
    }
}

/// The canvas on the letterbox, as the layer shows it.
fn framed(canvas: &Picture, layer: (u32, u32), at: (f64, f64), letterbox: [f32; 4]) -> Picture {
    if canvas.size == layer {
        return canvas.clone();
    }
    let ground = letterbox.map(|part| (part * 255.0).round() as u8);
    let (width, height) = (layer.0 as usize, layer.1 as usize);
    let mut rgba = ground.repeat(width * height);
    let (left, top) = (at.0.round() as i64, at.1.round() as i64);
    let from = (-left).max(0);
    let until = i64::from(canvas.size.0).min(width as i64 - left);
    let row_bytes = canvas.size.0 as usize * 4;
    for (row, pixels) in canvas.rgba.chunks_exact(row_bytes).enumerate() {
        let y = top + row as i64;
        if y < 0 || y >= height as i64 || from >= until {
            continue;
        }
        let start = (y as usize * width + (left + from) as usize) * 4;
        let pixels = &pixels[from as usize * 4..until as usize * 4];
        rgba[start..start + pixels.len()].copy_from_slice(pixels);
    }
    Picture { size: layer, rgba }
}

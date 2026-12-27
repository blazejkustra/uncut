//! The thread that keeps the player going: it opens files and lanes ahead of the playhead, starts
//! and stops playback in time, and tells the interface what happened. It may wait for files, so
//! nothing waits for it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use uncut_audio::{DeviceEvent, HostTime, SoundEvent};
use uncut_core::Timeline;
use uncut_core::sound::Measured;
use uncut_media::trouble;
use uncut_media::{MediaError, first_able};
use uncut_model::{Id, Media};
use uncut_scene::Fonts;

use super::lanes::Lanes;
use super::link::{Feed, Link, Scene, Task};
use super::source::program_of;
use super::stats::Counters;
use super::transport::{Extent, Transport};
use super::{PlayerEvent, Program, TellPlayer, View};
use crate::drawings::Drawings;
use crate::files::{Asked, Files};
use crate::{EngineError, MediaLibrary, Platform};

/// How often the lanes are looked after while something plays.
const TEND_EVERY: Duration = Duration::from_millis(100);
/// After a pause everything that isn't on screen is let go.
const LINGER: Duration = Duration::from_secs(10);

pub enum Order {
    /// With its number.
    Show(Program, u64),
    /// The transport was changed.
    Moved,
    View(View),
    Sound(SoundEvent),
    /// The library knows the levels of more sounds.
    LevelsChanged,
    /// All pictures of this jump are there.
    PicturesReady(u64),
    Promoted(Id),
    LaneFailed(Id),
    /// An item can't be drawn.
    Problem(Id, String),
    /// A picture that a component shows can't be read.
    Trouble(Id, MediaError),
    Failed(String),
    FileOpened,
    /// Copies may be there that were missing.
    FootageChanged,
    Quit,
}

enum Playing {
    Nothing,
    Timeline(Arc<Timeline>),
    /// A file that isn't open yet.
    Source {
        media: Id,
        fps: f64,
    },
}

/// What the thread works with, shared with the others.
pub struct Parts {
    pub library: Arc<dyn MediaLibrary>,
    pub files: Arc<Files>,
    pub transport: Arc<Transport>,
    pub link: Arc<Link>,
    pub counters: Arc<Counters>,
    pub events: TellPlayer,
    pub me: Sender<Order>,
}

pub struct Control {
    library: Arc<dyn MediaLibrary>,
    files: Arc<Files>,
    transport: Arc<Transport>,
    link: Arc<Link>,
    counters: Arc<Counters>,
    events: TellPlayer,
    me: Sender<Order>,
    lanes: Lanes,
    playing: Playing,
    /// The number of what plays.
    program: u64,
    fonts: Option<(Vec<PathBuf>, Arc<Fonts>)>,
    drawings: Drawings,
    /// Pixels of the screen for each of the canvas.
    view: Option<View>,
    sent: Option<Sent>,
    told_changes: u64,
    told_media: HashSet<Id>,
    told_items: HashMap<Id, String>,
    rests_since: Option<Instant>,
}

/// What the render thread knows.
struct Sent {
    timeline: Arc<Timeline>,
    lanes: Vec<(Id, [usize; 2], bool)>,
}

impl Control {
    pub fn new(platform: &Platform, parts: Parts) -> Self {
        let Parts {
            library,
            files,
            transport,
            link,
            counters,
            events,
            me,
        } = parts;
        let opened = me.clone();
        let woken = Arc::clone(&link);
        let lanes = Lanes::new(
            first_able(platform.decoders.clone()),
            Arc::clone(&files),
            Arc::clone(&library),
            Arc::new(move || {
                let _ = opened.send(Order::FileOpened);
            }),
            Arc::new(move || woken.wake()),
        );
        Self {
            library,
            files,
            transport,
            link,
            counters,
            events,
            me,
            lanes,
            playing: Playing::Nothing,
            program: 0,
            fonts: None,
            drawings: Drawings::default(),
            view: None,
            sent: None,
            told_changes: 0,
            told_media: HashSet::new(),
            told_items: HashMap::new(),
            rests_since: None,
        }
    }

    pub fn start(self, orders: Receiver<Order>) -> Result<(), EngineError> {
        let thread = thread::Builder::new().name("uncut-player".into());
        let started = thread.spawn(move || self.run(&orders));
        started.map(|_| ()).map_err(|error| {
            EngineError::Refused(format!(
                "The preview can't play: {}.",
                trouble::reason(&error)
            ))
        })
    }

    fn run(mut self, orders: &Receiver<Order>) {
        let mut patience = None;
        loop {
            let order = match patience {
                Some(limit) => orders.recv_timeout(limit),
                None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match order {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(order) => {
                    let waiting: Vec<_> = std::iter::once(order).chain(orders.try_iter()).collect();
                    if !self.obey_all(waiting) {
                        return;
                    }
                }
            }
            patience = self.go_on();
        }
    }

    /// Only the last of several programs counts. False when it's over.
    fn obey_all(&mut self, orders: Vec<Order>) -> bool {
        let is_program = |order: &Order| matches!(order, Order::Show(..));
        let last_program = orders.iter().rposition(is_program);
        for (index, order) in orders.into_iter().enumerate() {
            match order {
                Order::Quit => return false,
                Order::Show(program, number) if Some(index) == last_program => {
                    self.program = number;
                    self.show(program);
                }
                Order::Moved => self.rests_since = None,
                Order::Show(..) | Order::FileOpened => {}
                Order::FootageChanged => self.look_for_copies(),
                Order::View(view) => self.view = Some(view),
                Order::Sound(event) => self.hear(event),
                Order::LevelsChanged => self.mix_with_new_levels(),
                Order::PicturesReady(jump) => self.transport.pictures_are_ready(jump),
                Order::Promoted(item) => self.lanes.promote(&item),
                Order::LaneFailed(item) => self.lanes.note_failure(&item),
                Order::Problem(item, message) => self.tell_problem(item, message),
                Order::Trouble(media, error) => self.tell_trouble(media, error),
                Order::Failed(message) => (self.events)(PlayerEvent::Failed(message)),
            }
        }
        true
    }

    /// The mixer asks for a sound it couldn't get only for a new mix.
    fn look_for_copies(&mut self) {
        let had_lost = self.lanes.try_lost_again();
        if let Playing::Timeline(timeline) = &self.playing
            && had_lost
        {
            self.install(Arc::clone(timeline));
        }
    }

    /// Returns how long nothing needs to be done.
    fn go_on(&mut self) -> Option<Duration> {
        self.open_source();
        let until_start = self.transport.roll_when_ready();
        let until_end = self.transport.stop_at_the_end();
        self.tell_position();
        self.tend_lanes();
        let moment = self.transport.moment(HostTime::now());
        if moment.is_moving {
            self.rests_since = None;
            return Some(until_end.map_or(TEND_EVERY, |left| left.min(TEND_EVERY)));
        }
        if moment.is_waiting {
            self.rests_since = None;
            return until_start;
        }
        self.rest()
    }

    /// After a while the lanes that aren't on screen close. Those on screen close their decoders
    /// themselves.
    fn rest(&mut self) -> Option<Duration> {
        let since = *self.rests_since.get_or_insert_with(Instant::now);
        let left = LINGER.saturating_sub(since.elapsed());
        if !left.is_zero() {
            return Some(left);
        }
        if self.lanes.has_spare() {
            self.lanes.close_spare();
            self.counters.set_lanes(self.lanes.count());
            self.link.send(Task::Settle);
        }
        None
    }

    fn show(&mut self, program: Program) {
        self.lanes.start_over();
        self.told_items.clear();
        match program {
            Program::Timeline(timeline) => self.install(timeline),
            Program::Source { media, fps } => {
                self.clear();
                self.playing = Playing::Source { media, fps };
            }
            Program::Nothing => {
                self.clear();
                self.files.keep_only(&HashSet::new());
            }
        }
    }

    fn clear(&mut self) {
        self.playing = Playing::Nothing;
        self.lanes.clear();
        self.told_media.clear();
        self.sent = None;
        self.link.send(Task::Clear(self.program));
    }

    fn install(&mut self, timeline: Arc<Timeline>) {
        self.mix(&timeline);
        let media = &timeline.project().media;
        self.drawings.read(media, self.library.as_ref());
        self.close_files_of_others(media);
        self.playing = Playing::Timeline(timeline);
    }

    fn mix(&self, timeline: &Arc<Timeline>) {
        let envelope = |media: &str| self.library.envelope(&media.to_owned());
        let measured = Measured::of(timeline, &envelope);
        self.transport
            .set_mix(Arc::clone(timeline), Arc::new(measured));
    }

    fn mix_with_new_levels(&self) {
        if let Playing::Timeline(timeline) = &self.playing {
            self.mix(timeline);
        }
    }

    fn close_files_of_others(&self, media: &[Arc<Media>]) {
        let originals = media
            .iter()
            .filter_map(|media| self.library.original(&media.id));
        let proxies = media
            .iter()
            .filter_map(|media| self.library.proxy(&media.id));
        let in_use = self.lanes.addresses();
        self.files
            .keep_only(&originals.chain(proxies).chain(in_use).collect());
    }

    /// The source viewer's program needs its file.
    fn open_source(&mut self) {
        let Playing::Source { media, fps } = &self.playing else {
            return;
        };
        let (media, fps) = (media.clone(), *fps);
        let Some(address) = self.library.original(&media) else {
            let error = MediaError::NotFound("its file isn't known".into());
            return self.lose_source(media, error);
        };
        let opened = self.me.clone();
        let asked = self.files.ask(&address, move || {
            let _ = opened.send(Order::FileOpened);
        });
        let program = match asked {
            Asked::Opening => return,
            Asked::Failed(error) => Err(error),
            Asked::Open(file) => program_of(&file, &media, fps),
        };
        match program {
            Ok(timeline) => {
                self.transport.revise(Extent::of(&timeline));
                self.install(timeline);
            }
            Err(error) => self.lose_source(media, error),
        }
    }

    fn lose_source(&mut self, media: Id, error: MediaError) {
        self.playing = Playing::Nothing;
        self.transport.revise(Extent::NOTHING);
        self.tell_trouble(media, error);
    }

    fn hear(&mut self, event: SoundEvent) {
        match event {
            SoundEvent::Ready(sample) => self.transport.sound_is_ready(sample),
            SoundEvent::Failed(media, error) => self.tell_trouble(media, error),
            SoundEvent::Device(DeviceEvent::Changed) => {}
            SoundEvent::Device(DeviceEvent::Lost) => {
                let message = "There is no sound output, so it plays without sound.";
                (self.events)(PlayerEvent::Failed(message.into()));
            }
        }
    }

    fn tend_lanes(&mut self) {
        let Playing::Timeline(timeline) = &self.playing else {
            return;
        };
        let timeline = Arc::clone(timeline);
        let moment = self.transport.moment(HostTime::now());
        let canvas = timeline.project().canvas.width;
        let scale = self.view.map_or(1.0, |view| view.picture.w / canvas);
        self.lanes.tend(&timeline, &moment, scale);
        self.counters.set_lanes(self.lanes.count());
        for (media, error) in self.lanes.take_troubles() {
            self.tell_trouble(media, error);
        }
        self.send_scene(&timeline);
    }

    fn send_scene(&mut self, timeline: &Arc<Timeline>) {
        let slots = self.lanes.slots();
        let place = |feed: &Option<Feed>| {
            feed.as_ref()
                .map_or(0, |feed| Arc::as_ptr(&feed.source).addr())
        };
        let mut lanes: Vec<_> = slots
            .iter()
            .map(|(item, slot)| {
                let lanes = [place(&slot.lane), place(&slot.successor)];
                (item.clone(), lanes, slot.is_lost)
            })
            .collect();
        lanes.sort_unstable();
        let is_known = self
            .sent
            .as_ref()
            .is_some_and(|sent| Arc::ptr_eq(&sent.timeline, timeline) && sent.lanes == lanes);
        if is_known {
            return;
        }
        let scene = Scene {
            program: self.program,
            timeline: Arc::clone(timeline),
            fonts: self.fonts(),
            drawings: self.drawings.by_media(),
            lanes: slots,
        };
        self.link.send(Task::Scene(Arc::new(scene)));
        self.sent = Some(Sent {
            timeline: Arc::clone(timeline),
            lanes,
        });
    }

    fn fonts(&mut self) -> Arc<Fonts> {
        let brand = self.library.brand_fonts();
        if let Some((paths, fonts)) = &self.fonts
            && *paths == brand
        {
            return Arc::clone(fonts);
        }
        let fonts = Fonts::load(&brand);
        self.fonts = Some((brand, Arc::clone(&fonts)));
        fonts
    }

    fn tell_position(&mut self) {
        let changes = self.transport.changes();
        if changes == self.told_changes {
            return;
        }
        self.told_changes = changes;
        self.link.wake();
        let moment = self.transport.moment(HostTime::now());
        (self.events)(PlayerEvent::Moved(moment.position()));
    }

    /// Once for each media until another program shows.
    fn tell_trouble(&mut self, media: Id, error: MediaError) {
        if self.told_media.insert(media.clone()) {
            (self.events)(PlayerEvent::Media { media, error });
        }
    }

    fn tell_problem(&mut self, item: Id, message: String) {
        if self.told_items.get(&item) != Some(&message) {
            self.told_items.insert(item.clone(), message.clone());
            (self.events)(PlayerEvent::Graphic { item, message });
        }
    }
}

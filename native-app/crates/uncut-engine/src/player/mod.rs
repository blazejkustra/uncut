//! Plays a program in a window: a thread that keeps the lanes and the transport, a thread that
//! draws, and the handle to both.

mod budget;
pub(crate) mod cast;
mod control;
mod drawings;
mod lanes;
mod link;
mod rehearsal;
mod render;
mod screen;
mod source;
mod stats;
mod target;
mod transport;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Sender, bounded, unbounded};
use uncut_audio::{HostTime, Level, LiveMix, Meters, OpenSound, SoundEvent};
use uncut_core::Timeline;
use uncut_core::clip_box::Rect;
use uncut_media::{LanePool, MediaError, SoundShelf};
use uncut_model::Id;
use uncut_render::{Picture, Presenter};

use crate::files::Files;
use crate::{EngineError, MediaLibrary, Pacer, Platform, PlayheadTrack};
use control::{Control, Order, Parts};
use link::{Link, Task};
use stats::Counters;
use transport::{Extent, Kind, Transport};

pub use screen::Surface;

/// How long `last_picture` waits for the pictures it needs.
const PICTURE_LIMIT: Duration = Duration::from_secs(1);

pub type TellPlayer = Arc<dyn Fn(PlayerEvent) + Send + Sync>;

/// A handle to the player's threads. Every call returns at once unless it says otherwise.
/// The threads end with the last clone.
#[derive(Clone)]
pub struct Player(Arc<Handle>);

struct Handle {
    transport: Arc<Transport>,
    link: Arc<Link>,
    orders: Sender<Order>,
    counters: Arc<Counters>,
}

pub enum Program {
    Timeline(Arc<Timeline>),
    /// The source viewer: one file at a rate.
    Source {
        media: Id,
        fps: f64,
    },
    Nothing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Position {
    /// Fractional while playing.
    pub frame: f64,
    /// 0 at rest.
    pub rate: f64,
    /// Play was asked for and the first pictures or sound aren't ready.
    pub waiting: bool,
}

/// Called on the player's threads. The interface moves them to its own.
#[derive(Clone, Debug)]
pub enum PlayerEvent {
    /// Play, pause, seek, the end, waiting. While it plays, read `position()`.
    Moved(Position),
    Media {
        media: Id,
        error: MediaError,
    },
    Graphic {
        item: Id,
        message: String,
    },
    /// The player goes on without the thing that failed.
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerStats {
    /// Pictures of a project given to the screen. One that wouldn't change isn't drawn again.
    pub drawn: u64,
    /// Source frames that were due and never shown.
    pub skipped: u64,
    /// Drawn after their deadline.
    pub late: u64,
    /// How long a picture stood because the next one wasn't decoded.
    pub stalled: Duration,
    /// The longest time from one tick to the next while it plays.
    pub slowest: Duration,
    pub frame_bytes: u64,
    pub reference_bytes: u64,
    pub lanes: u32,
}

/// Where the canvas goes in the layer, in its pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The layer size this was computed for. The render thread uses it once the layer has that size.
    pub layer: (u32, u32),
    pub picture: Rect,
    pub letterbox: [f32; 4],
}

impl Player {
    pub fn start(
        platform: Platform,
        library: Arc<dyn MediaLibrary>,
        events: TellPlayer,
    ) -> Result<Self, EngineError> {
        let (orders, asked) = unbounded();
        let files = Files::new(platform.tools.clone());
        let sounds = orders.clone();
        let mix = LiveMix::new(
            open_sounds(Arc::clone(&files), Arc::clone(&library)),
            platform.sound.clone(),
            Arc::new(move |event: SoundEvent| {
                let _ = sounds.send(Order::Sound(event));
            }),
        );
        let transport = Arc::new(Transport::new(mix));
        let counters = Arc::new(Counters::default());
        let link = render::start(
            &platform,
            (Arc::clone(&library), Arc::clone(&files)),
            Arc::clone(&transport),
            Arc::clone(&counters),
            orders.clone(),
        )?;
        let parts = Parts {
            library,
            files,
            events,
            transport: Arc::clone(&transport),
            link: Arc::clone(&link),
            counters: Arc::clone(&counters),
            me: orders.clone(),
        };
        Control::new(&platform, parts).start(asked)?;
        Ok(Self(Arc::new(Handle {
            transport,
            link,
            orders,
            counters,
        })))
    }

    /// What plays. A new revision of the same project keeps the position and goes on playing.
    pub fn show(&self, program: Program) {
        let (kind, extent) = match &program {
            Program::Timeline(timeline) => (Kind::Timeline, Extent::of(timeline)),
            Program::Source { .. } => (Kind::Source, Extent::UNKNOWN),
            Program::Nothing => (Kind::Nothing, Extent::NOTHING),
        };
        let number = self.0.transport.show(kind, extent);
        self.0.link.wake();
        self.0.order(Order::Show(program, number));
    }

    /// The library may have copies of footage that it didn't have before. What plays on goes on
    /// with what it has, and what a clip couldn't show for want of its copy comes.
    pub fn footage_changed(&self) {
        self.0.order(Order::FootageChanged);
    }

    /// 1, 2, 4, 8 and their negatives. Anything but 1 is silent.
    pub fn play(&self, rate: f64) {
        self.0.transport.play(rate);
        self.0.moved();
    }

    pub fn pause(&self) {
        self.0.transport.pause();
        self.0.moved();
    }

    /// Clamped to the program. The end itself is allowed, one frame past the last.
    pub fn seek(&self, frame: f64) {
        self.0.transport.seek(frame);
        self.0.moved();
    }

    /// Like `seek`, for a drag: uses proxies, and drops all but the newest. The sound stops until
    /// `end_scrub`.
    pub fn scrub(&self, frame: f64) {
        self.0.transport.scrub(frame);
        self.0.moved();
    }

    pub fn end_scrub(&self) {
        self.0.transport.end_scrub();
        self.0.moved();
    }

    /// Shows another frame while the pointer hovers, without moving the playhead.
    pub fn skim(&self, frame: Option<f64>) {
        self.0.transport.skim(frame);
        self.0.moved();
    }

    /// For when the library knows the levels of more sounds than it did. What plays is mixed anew with
    /// them.
    pub fn levels_changed(&self) {
        self.0.order(Order::LevelsChanged);
    }

    pub fn set_loudness_gain(&self, db: f64) {
        self.0.transport.set_loudness_gain(db);
    }

    /// Volume of the preview only, 0 to 1.
    pub fn set_volume(&self, volume: f32) {
        self.0.transport.set_volume(volume);
    }

    pub fn position(&self) -> Position {
        self.0.transport.moment(HostTime::now()).position()
    }

    /// Of what leaves the speaker now: the whole mix, and each track.
    pub fn meters(&self) -> (Meters, HashMap<Id, Level>) {
        let levels = self.0.transport.levels();
        levels.map_or_else(Default::default, |levels| (levels.master, levels.tracks))
    }

    pub fn stats(&self) -> PlayerStats {
        let used = LanePool::shared().used();
        PlayerStats {
            frame_bytes: used.frame_bytes,
            reference_bytes: used.reference_bytes,
            ..self.0.counters.read()
        }
    }

    /// The last picture the viewer composed, for the driver. Blocks up to a second.
    pub fn last_picture(&self) -> Option<Picture> {
        let (reply, answer) = bounded(1);
        self.0.link.send(Task::Picture(reply));
        answer.recv_timeout(2 * PICTURE_LIMIT).ok().flatten()
    }

    /// Gives the player a window to draw in, in place of any other. Playback goes on.
    pub fn attach<P: Presenter>(&self, presenter: P, pacer: Box<dyn Pacer>) -> Surface<P> {
        screen::attach(presenter, pacer, &self.0.link)
    }

    pub fn set_view(&self, view: View) {
        self.0.link.send(Task::View(view));
        self.0.order(Order::View(view));
    }

    pub fn set_playhead(&self, playhead: Option<PlayheadTrack>) {
        self.0.link.send(Task::Playhead(playhead));
    }
}

impl Handle {
    fn moved(&self) {
        self.link.wake();
        self.order(Order::Moved);
    }

    fn order(&self, order: Order) {
        // The thread ends only with the last handle.
        let _ = self.orders.send(order);
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.transport.pause();
        self.order(Order::Quit);
        self.link.send(Task::Quit);
    }
}

pub(crate) fn open_sounds(files: Arc<Files>, library: Arc<dyn MediaLibrary>) -> OpenSound {
    let shelf = SoundShelf::default();
    Arc::new(move |media, reversed| {
        let address = match reversed {
            Some(part) => library.reversed(media, part),
            None => library.original(media),
        };
        match address {
            Some(address) => shelf.sound(&files.open(&address)?),
            None if reversed.is_some() => Ok(None),
            None => Err(MediaError::NotFound("its file isn't known".into())),
        }
    })
}

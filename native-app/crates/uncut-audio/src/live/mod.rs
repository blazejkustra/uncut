use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use crossbeam_channel::{Sender, unbounded};
use uncut_core::Timeline;
use uncut_core::sound::Measured;
use uncut_media::MediaError;
use uncut_model::Id;

mod desk;
mod output;
#[cfg(test)]
mod tests;

use crate::playout::Volume;
use crate::{
    AudioClock, AudioDevice, AudioError, Cut, DeviceEvent, HostTime, Levels, OpenSound, playout,
};
use desk::{Desk, Order};

/// How much of what was heard last the levels tell of, in samples: 43 ms, longer than a picture.
const LEVELS_OVER: f64 = 2048.0;

/// Makes the output. Called on the mix thread when something plays for the first time.
pub type MakeDevice = Arc<dyn Fn() -> Result<Box<dyn AudioDevice>, AudioError> + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum SoundEvent {
    /// The beginning of what was cued at this sample is mixed. It plays at once after `roll`.
    Ready(u64),
    Device(DeviceEvent),
    /// The sound of a media can't be read. It is left out.
    Failed(Id, MediaError),
}

/// The levels of the blocks that are on their way to the speaker.
type Recent = Arc<Mutex<VecDeque<Levels>>>;

/// The mix as it plays: a thread that stays 200 ms ahead of the output. Every call returns at once.
/// The thread and the output end with it.
pub struct LiveMix {
    orders: Sender<Order>,
    clock: Arc<AudioClock>,
    recent: Recent,
    volume: Arc<Volume>,
}

impl LiveMix {
    /// Without a device the host's clock keeps the time. `events` comes from other threads.
    pub fn new(
        open: OpenSound,
        device: Option<MakeDevice>,
        events: Arc<dyn Fn(SoundEvent) + Send + Sync>,
    ) -> Self {
        let (orders, asked) = unbounded();
        let (feeder, playout, clock) = playout();
        let recent = Recent::default();
        let volume = playout.volume();
        let output = output::Output::new(device, playout, Arc::clone(&clock), orders.clone());
        let desk = Desk::new(open, feeder, output, Arc::clone(&recent), events);
        thread::Builder::new()
            .name("uncut-mix".into())
            .spawn(move || desk.run(&asked))
            .expect("a thread for the mix");
        Self {
            orders,
            clock,
            recent,
            volume,
        }
    }

    /// What plays. While it plays, the old mix goes over into the new one within a few milliseconds.
    pub fn show(&self, timeline: Arc<Timeline>, measured: Arc<Measured>) {
        let epoch = self.clock.raise(Cut::Replace);
        self.order(Order::Show {
            epoch,
            timeline,
            measured,
        });
    }

    /// Silent at once. Gets ready to play from a sample, and tells when it is.
    pub fn cue(&self, sample: u64) {
        let epoch = self.clock.raise(Cut::Silence);
        self.order(Order::Cue { epoch, sample });
    }

    /// Plays what was cued, as far as it is ready.
    pub fn roll(&self) {
        self.order(Order::Roll);
    }

    /// Silent at once.
    pub fn pause(&self) {
        self.clock.raise(Cut::Silence);
        self.order(Order::Pause);
    }

    /// The gain before the limiter that brings the mix to its target.
    pub fn set_loudness_gain(&self, db: f64) {
        let epoch = self.clock.raise(Cut::Replace);
        self.order(Order::Loudness { epoch, db });
    }

    /// Of this output only, 0 to 1. The levels don't change.
    pub fn set_volume(&self, volume: f32) {
        self.volume.set(volume);
    }

    /// The time everything else follows.
    pub fn clock(&self) -> &Arc<AudioClock> {
        &self.clock
    }

    /// Of what leaves the speaker now and did in the last 43 ms. None in silence.
    pub fn levels(&self) -> Option<Levels> {
        let heard = self.clock.heard(HostTime::now())?;
        let recent = locked(&self.recent);
        let is_heard = |levels: &&Levels| {
            let ago = heard.sample - levels.sample as f64;
            (0.0..LEVELS_OVER).contains(&ago)
        };
        let blocks: Vec<_> = recent.iter().filter(is_heard).collect();
        Levels::together(&blocks)
    }

    fn order(&self, order: Order) {
        // The thread ends only when this is dropped.
        let _ = self.orders.send(order);
    }
}

impl Drop for LiveMix {
    fn drop(&mut self) {
        self.pause();
        self.order(Order::Quit);
    }
}

fn locked(recent: &Recent) -> MutexGuard<'_, VecDeque<Levels>> {
    recent.lock().unwrap_or_else(PoisonError::into_inner)
}

use std::sync::Arc;

use rtrb::{Producer, RingBuffer};

mod stream;
mod volume;

use crate::clock::Pen;
use crate::{AudioClock, Block, HostTime, RATE};
use stream::{Queued, Stream};
pub(crate) use volume::Volume;

/// 200 ms, as long as the mix is ahead of the callback.
const AHEAD: usize = 20;
/// Room for the blocks of a few cuts, until the callback comes and drops the old ones.
const CAPACITY: usize = 4 * AHEAD;
/// 5 ms, for a sound that starts or stops.
const FADE: usize = RATE as usize / 200;
/// 3 ms, from one mix over to the next.
const CROSSFADE: usize = 3 * RATE as usize / 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// Seek, pause, stop: silent at once, with a 5 ms fade.
    Silence,
    /// Mute, solo, an edit: the old blocks play until the first new ones, then crossfade.
    Replace,
}

/// The three ends of the ring between the mix thread, the callback and the player. 200 ms long.
pub fn playout() -> (Feeder, Playout, Arc<AudioClock>) {
    let (blocks, played) = RingBuffer::new(CAPACITY);
    let clock = Arc::new(AudioClock::default());
    let feeder = Feeder {
        blocks,
        clock: Arc::clone(&clock),
        epoch: 0,
        pushed: 0,
    };
    let playout = Playout {
        stream: Stream::new(played),
        risen: 0,
        clock: Arc::clone(&clock),
        pen: Pen::default(),
        volume: Arc::default(),
        loudness: 1.0,
    };
    (feeder, playout, clock)
}

/// The end of the mix thread.
#[derive(Debug)]
pub struct Feeder {
    blocks: Producer<Queued>,
    clock: Arc<AudioClock>,
    epoch: u32,
    pushed: usize,
}

impl Feeder {
    /// Blocks that fit now.
    pub fn room(&self) -> usize {
        let free = self.blocks.slots();
        free.min(AHEAD.saturating_sub(self.waiting()))
    }

    /// Blocks of this epoch that haven't been played.
    pub(crate) fn waiting(&self) -> usize {
        (CAPACITY - self.blocks.slots()).min(self.pushed)
    }

    /// Blocks pushed in this epoch.
    pub(crate) fn pushed(&self) -> usize {
        self.pushed
    }

    /// `sample` is the project position of the block's first sample. False when full.
    pub fn push(&mut self, sample: u64, block: &Block) -> bool {
        let queued = Queued {
            epoch: self.epoch,
            sample,
            block: *block,
        };
        let is_in = self.room() > 0 && self.blocks.push(queued).is_ok();
        self.pushed += usize::from(is_in);
        is_in
    }

    /// Raises the epoch: every block pushed before is dropped by the callback.
    pub fn cut(&mut self, kind: Cut) -> u32 {
        let epoch = self.clock.raise(kind);
        self.go_on_in(epoch);
        epoch
    }

    /// What is pushed from now on belongs to an epoch that somebody else has raised.
    pub(crate) fn go_on_in(&mut self, epoch: u32) {
        if epoch > self.epoch {
            self.epoch = epoch;
            self.pushed = 0;
        }
    }
}

/// The end inside the device's callback. No allocation, lock or log.
#[derive(Debug)]
pub struct Playout {
    stream: Stream,
    /// How far a sound that has started has faded in, in samples.
    risen: usize,
    clock: Arc<AudioClock>,
    pen: Pen,
    volume: Arc<Volume>,
    /// The volume at the end of the last sound given out.
    loudness: f32,
}

impl Playout {
    pub(crate) fn volume(&self) -> Arc<Volume> {
        Arc::clone(&self.volume)
    }

    /// `at` is when the first sample of `out` leaves the callback, without the output's delay.
    pub fn fill(&mut self, out: &mut [[f32; 2]], at: HostTime) {
        out.fill([0.0; 2]);
        let silenced = self.clock.cuts.now().silenced;
        let done = if self.stream.epoch().is_some_and(|epoch| epoch < silenced) {
            self.fade_out(out, at)
        } else {
            self.cross_over(out, at)
        };
        self.stream.drop_older_than(silenced);
        let rest = &mut out[done..];
        self.play_on(rest, at.after(done as f64 / f64::from(RATE)));
        self.apply_volume(out);
    }

    fn apply_volume(&mut self, out: &mut [[f32; 2]]) {
        let (from, to) = (self.loudness, self.volume.get());
        self.loudness = to;
        if from == 1.0 && to == 1.0 {
            return;
        }
        let count = out.len();
        for (k, sample) in out.iter_mut().enumerate() {
            scale(sample, from + (to - from) * share(k, count));
        }
    }

    fn fade_out(&mut self, out: &mut [[f32; 2]], at: HostTime) -> usize {
        let fade = out.len().min(FADE);
        let tail = &mut out[..fade];
        self.take(tail, at);
        for (k, sample) in tail.iter_mut().enumerate() {
            scale(sample, 1.0 - share(k, fade));
        }
        self.stop();
        fade
    }

    /// The epoch of a mix that takes over in the next callback of `count` samples.
    pub(crate) fn newer_mix(&mut self, count: usize) -> Option<u32> {
        self.stream.newer_epoch(count)
    }

    /// Over to a newer mix of the same moment, once enough of it is there.
    fn cross_over(&mut self, out: &mut [[f32; 2]], at: HostTime) -> usize {
        let Some(newer) = self.newer_mix(out.len()) else {
            return 0;
        };
        let fade = out.len().min(CROSSFADE);
        let mut old = [[0.0; 2]; CROSSFADE];
        let here = self.stream.position();
        self.stream.take(&mut old[..fade]);
        self.stream.go_over_to(newer, here);
        self.take(&mut out[..fade], at);
        for (k, (sample, old)) in out.iter_mut().zip(&old[..fade]).enumerate() {
            let new = share(k, fade);
            scale(sample, new);
            sample[0] += old[0] * (1.0 - new);
            sample[1] += old[1] * (1.0 - new);
        }
        fade
    }

    fn play_on(&mut self, out: &mut [[f32; 2]], at: HostTime) {
        if self.stream.epoch().is_none() && !self.stream.start(out.len()) {
            return;
        }
        let taken = self.take(out, at);
        for sample in &mut out[..taken] {
            if self.risen == FADE {
                break;
            }
            scale(sample, share(self.risen, FADE));
            self.risen += 1;
        }
        if taken < out.len() {
            self.stop();
        }
    }

    /// Takes what is there and tells the clock.
    fn take(&mut self, out: &mut [[f32; 2]], at: HostTime) -> usize {
        let (epoch, position) = (self.stream.epoch(), self.stream.position());
        let taken = self.stream.take(out);
        if let Some(epoch) = epoch
            && taken > 0
        {
            let at = self.clock.at_speaker(at);
            let line = &self.clock.line;
            self.pen.play(line, epoch, position as f64, at, taken);
        }
        taken
    }

    fn stop(&mut self) {
        self.stream.stop();
        self.pen.stop(&self.clock.line);
        self.risen = 0;
    }
}

fn share(k: usize, of: usize) -> f32 {
    (k + 1) as f32 / (of + 1) as f32
}

fn scale(sample: &mut [f32; 2], by: f32) {
    sample[0] *= by;
    sample[1] *= by;
}
